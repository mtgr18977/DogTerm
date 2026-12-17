#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! DogTerm: terminal moderno para Windows.
#![allow(clippy::collapsible_if)]

mod config;
mod input;
mod renderer;
mod terminal;
mod theme;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as TermEvent, WindowSize};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::Rgb as AnsiRgb;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use config::Config;
use renderer::{Renderer, viewport_to_point};
use terminal::{Session, UserEvent};
use theme::Theme;

#[derive(Default)]
struct Args {
    screenshot: Option<PathBuf>,
    command: Option<String>,
    delay_ms: u64,
    mode: Option<String>,
    accent: Option<String>,
}

fn parse_args() -> Args {
    let mut args = Args {
        delay_ms: 2500,
        ..Default::default()
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--screenshot" => args.screenshot = it.next().map(PathBuf::from),
            "--command" | "-e" => args.command = it.next(),
            "--delay" => args.delay_ms = it.next().and_then(|v| v.parse().ok()).unwrap_or(2500),
            "--modo" | "--mode" => args.mode = it.next(),
            "--acento" | "--accent" => args.accent = it.next(),
            "--version" | "-V" => {
                println!("DogTerm {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "DogTerm {}\n\nUso: dogterm [--command \"cmd\"] [--modo claro|escuro] [--acento caramelo|oceano|floresta|lavanda|cereja|grafite]\n             [--screenshot arquivo.png [--delay ms]]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => log::warn!("argumento ignorado: {other}"),
        }
    }
    args
}

/// Comando passado em --command, executado pelo shell padrão.
fn command_for(cmd: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("cmd.exe".into(), vec!["/C".into(), cmd.into()])
    } else {
        ("/bin/sh".into(), vec!["-c".into(), cmd.into()])
    }
}

struct State {
    window: Arc<Window>,
    renderer: Renderer,
    session: Session,
    theme: Theme,
    focused: bool,
    selecting: bool,
    mouse: (f64, f64),
}

struct App {
    config: Config,
    args: Args,
    proxy: EventLoopProxy<UserEvent>,
    state: Option<State>,
    modifiers: ModifiersState,
    started: Instant,
    clipboard: Option<arboard::Clipboard>,
}

impl App {
    fn theme_for(&self, system: Option<winit::window::Theme>) -> Theme {
        self.config.theme(system)
    }

    fn copy_selection(&mut self) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        let text = state.session.term.lock().selection_to_string();
        match (text, self.clipboard.as_mut()) {
            (Some(text), Some(cb)) if !text.is_empty() => {
                let _ = cb.set_text(text);
                true
            }
            _ => false,
        }
    }

    fn paste(&mut self) {
        let Some(text) = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok()) else {
            return;
        };
        let Some(state) = &self.state else { return };
        let bracketed = state
            .session
            .term
            .lock()
            .mode()
            .contains(TermMode::BRACKETED_PASTE);
        state.session.write(input::paste_bytes(&text, bracketed));
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("DogTerm")
            .with_inner_size(LogicalSize::new(960.0, 600.0))
            .with_min_inner_size(LogicalSize::new(320.0, 200.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("criar janela"));
        let theme = self.theme_for(window.theme());
        window.set_theme(Some(match theme.mode {
            theme::Mode::Dark => winit::window::Theme::Dark,
            theme::Mode::Light => winit::window::Theme::Light,
        }));

        let renderer = pollster::block_on(Renderer::new(
            window.clone(),
            event_loop.owned_display_handle(),
            self.config.fonte.as_deref(),
            self.config.tamanho_fonte,
        ));
        let command = self.args.command.as_deref().map(command_for);
        let session = Session::spawn(
            &self.config,
            renderer.grid_size(),
            self.proxy.clone(),
            command,
        )
        .expect("iniciar o shell");

        if let Some(path) = &self.args.screenshot {
            log::info!("captura em {} ms -> {}", self.args.delay_ms, path.display());
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                self.started + Duration::from_millis(self.args.delay_ms),
            ));
        }

        window.request_redraw();
        self.state = Some(State {
            window,
            renderer,
            session,
            theme,
            focused: true,
            selecting: false,
            mouse: (0.0, 0.0),
        });
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        if !matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            return;
        }
        let (Some(path), Some(state)) = (self.args.screenshot.clone(), self.state.as_mut()) else {
            return;
        };
        let term = state.session.term.lock();
        // Texto da tela ao lado da imagem: ajuda a separar erro de PTY de erro de desenho.
        let mut text = String::new();
        let mut last_line = None;
        for cell in term.grid().display_iter() {
            if last_line.is_some_and(|l| l != cell.point.line) {
                text.push('\n');
            }
            last_line = Some(cell.point.line);
            text.push(cell.c);
        }
        let info = format!(
            "GPU: {}\nfonte: {}\ncelula: {}x{}\n\n{}",
            state.renderer.adapter_info,
            state.renderer.font_family(),
            state.renderer.cell_width,
            state.renderer.cell_height,
            text
        );
        let _ = std::fs::write(path.with_extension("txt"), info);
        match state.renderer.screenshot(&*term, &state.theme, &path) {
            Ok(()) => println!(
                "captura salva em {} (GPU: {})",
                path.display(),
                state.renderer.adapter_info
            ),
            Err(e) => eprintln!("falha na captura: {e}"),
        }
        drop(term);
        event_loop.exit();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::Term(event) = event;
        let Some(state) = &mut self.state else { return };
        match event {
            TermEvent::Wakeup | TermEvent::MouseCursorDirty | TermEvent::CursorBlinkingChange => {
                state.window.request_redraw()
            }
            TermEvent::Title(title) => state.window.set_title(&format!("{title} — DogTerm")),
            TermEvent::ResetTitle => state.window.set_title("DogTerm"),
            TermEvent::PtyWrite(text) => state.session.write(text.into_bytes()),
            TermEvent::ClipboardStore(_, text) => {
                if let Some(cb) = self.clipboard.as_mut() {
                    let _ = cb.set_text(text);
                }
            }
            TermEvent::ClipboardLoad(_, format) => {
                if let Some(text) = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok()) {
                    state.session.write(format(&text).into_bytes());
                }
            }
            TermEvent::ColorRequest(index, format) => {
                let t = &state.theme;
                let c = match index {
                    256 => t.foreground,
                    257 => t.background,
                    258 => t.cursor,
                    i if i < 256 => t.palette[i],
                    _ => t.foreground,
                };
                state.session.write(
                    format(AnsiRgb {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                    })
                    .into_bytes(),
                );
            }
            TermEvent::TextAreaSizeRequest(format) => {
                let g = state.renderer.grid_size();
                let size = WindowSize {
                    num_lines: g.lines as u16,
                    num_cols: g.columns as u16,
                    cell_width: g.cell_width as u16,
                    cell_height: g.cell_height as u16,
                };
                state.session.write(format(size).into_bytes());
            }
            TermEvent::Exit | TermEvent::ChildExit(_) => {
                if self.args.screenshot.is_none() {
                    event_loop.exit();
                }
            }
            TermEvent::Bell => {}
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Resized(size) => {
                let Some(state) = &mut self.state else { return };
                state.renderer.resize(size.width, size.height);
                let grid = state.renderer.grid_size();
                state.session.resize(grid);
                state.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let Some(state) = &mut self.state else { return };
                state.renderer.set_scale(scale_factor as f32);
                let grid = state.renderer.grid_size();
                state.session.resize(grid);
            }
            WindowEvent::ThemeChanged(system) => {
                let theme = self.theme_for(Some(system));
                if let Some(state) = &mut self.state {
                    state.theme = theme;
                    state.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                if let Some(state) = &mut self.state {
                    state.focused = focused;
                    state.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(state) = &mut self.state else { return };
                let term = state.session.term.lock();
                state.renderer.render(&*term, &state.theme, state.focused);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let mods = self.modifiers;
                let ctrl_shift = mods.control_key() && mods.shift_key();
                if ctrl_shift {
                    if let Key::Character(c) = &event.logical_key {
                        match c.to_lowercase().as_str() {
                            "c" => {
                                self.copy_selection();
                                return;
                            }
                            "v" => {
                                self.paste();
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                let Some(state) = &mut self.state else { return };
                if mods.control_key() && !mods.shift_key() {
                    if let Key::Character(c) = &event.logical_key {
                        let delta = match c.as_str() {
                            "=" | "+" => Some(1.0),
                            "-" => Some(-1.0),
                            _ => None,
                        };
                        if let Some(d) = delta {
                            state.renderer.change_font_size(d);
                            let grid = state.renderer.grid_size();
                            state.session.resize(grid);
                            state.window.request_redraw();
                            return;
                        }
                    }
                }
                if mods.shift_key() && !mods.control_key() {
                    let scroll = match event.logical_key {
                        Key::Named(NamedKey::PageUp) => Some(Scroll::PageUp),
                        Key::Named(NamedKey::PageDown) => Some(Scroll::PageDown),
                        _ => None,
                    };
                    if let Some(s) = scroll {
                        state.session.term.lock().scroll_display(s);
                        state.window.request_redraw();
                        return;
                    }
                }
                let app_cursor = state
                    .session
                    .term
                    .lock()
                    .mode()
                    .contains(TermMode::APP_CURSOR);
                if let Some(bytes) = input::key_to_bytes(&event, mods, app_cursor) {
                    {
                        let mut term = state.session.term.lock();
                        term.scroll_display(Scroll::Bottom);
                        term.selection = None;
                    }
                    state.session.write(bytes);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let Some(state) = &mut self.state else { return };
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 3.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.y / state.renderer.cell_height as f64) as i32
                    }
                };
                if lines == 0 {
                    return;
                }
                let mut term = state.session.term.lock();
                if term.mode().contains(TermMode::ALT_SCREEN)
                    && term.mode().contains(TermMode::ALTERNATE_SCROLL)
                {
                    let seq: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
                    let bytes = seq.repeat(lines.unsigned_abs() as usize);
                    drop(term);
                    state.session.write(bytes);
                } else {
                    term.scroll_display(Scroll::Delta(lines));
                    drop(term);
                    state.window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let Some(state) = &mut self.state else { return };
                state.mouse = (position.x, position.y);
                if state.selecting {
                    let (row, col, right) = state.renderer.cell_at(position.x, position.y);
                    let mut term = state.session.term.lock();
                    let offset = term.grid().display_offset();
                    let point = viewport_to_point(row, col, offset);
                    if let Some(sel) = term.selection.as_mut() {
                        sel.update(point, if right { Side::Right } else { Side::Left });
                    }
                    drop(term);
                    state.window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => match (button, button_state) {
                (MouseButton::Left, ElementState::Pressed) => {
                    let Some(state) = &mut self.state else { return };
                    let (row, col, right) = state.renderer.cell_at(state.mouse.0, state.mouse.1);
                    let mut term = state.session.term.lock();
                    let offset = term.grid().display_offset();
                    let point = viewport_to_point(row, col, offset);
                    let side = if right { Side::Right } else { Side::Left };
                    term.selection = Some(Selection::new(SelectionType::Simple, point, side));
                    drop(term);
                    state.selecting = true;
                    state.window.request_redraw();
                }
                (MouseButton::Left, ElementState::Released) => {
                    if let Some(state) = &mut self.state {
                        state.selecting = false;
                    }
                }
                (MouseButton::Right, ElementState::Pressed) => {
                    // Como no Windows Terminal: copia se houver seleção, senão cola.
                    if self.copy_selection() {
                        if let Some(state) = &mut self.state {
                            state.session.term.lock().selection = None;
                            state.window.request_redraw();
                        }
                    } else {
                        self.paste();
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = parse_args();
    let mut config = Config::load();
    if let Some(m) = &args.mode {
        config.modo = m.clone();
    }
    if let Some(a) = &args.accent {
        config.acento = a.clone();
    }

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .expect("criar loop de eventos");
    let proxy = event_loop.create_proxy();
    let mut app = App {
        config,
        args,
        proxy,
        state: None,
        modifiers: ModifiersState::empty(),
        started: Instant::now(),
        clipboard: arboard::Clipboard::new().ok(),
    };
    event_loop.run_app(&mut app).expect("executar o DogTerm");
}
