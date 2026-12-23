#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! DogTerm: terminal moderno para Windows.
#![allow(clippy::collapsible_if)]

mod config;
mod farejadas;
mod input;
mod osc;
mod renderer;
mod terminal;
mod theme;

use std::collections::HashMap;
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
use farejadas::{NodeId, Tree};
use renderer::{Renderer, Sidebar, viewport_to_point};
use terminal::{Session, UserEvent};
use theme::Theme;

#[derive(Default)]
struct Args {
    screenshot: Option<PathBuf>,
    command: Option<String>,
    delay_ms: u64,
    mode: Option<String>,
    accent: Option<String>,
    demo_farejadas: bool,
    /// Força a escala da tela (1.25 = 125%), para os testes do CI.
    scale: Option<f32>,
    /// Layout de teclado do Windows (00010416 = ABNT2), para os testes do CI.
    keyboard: Option<String>,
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
            "--escala" | "--scale" => args.scale = it.next().and_then(|v| v.parse().ok()),
            "--teclado" => args.keyboard = it.next(),
            "--modo" | "--mode" => args.mode = it.next(),
            "--acento" | "--accent" => args.accent = it.next(),
            "--demo-farejadas" => args.demo_farejadas = true,
            "--version" | "-V" => {
                println!("DogTerm {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "DogTerm {}\n\nUso: dogterm [--command \"cmd\"] [--modo claro|escuro] [--acento caramelo|oceano|floresta|lavanda|cereja|grafite]\n             [--screenshot arquivo.png [--delay ms] [--demo-farejadas] [--escala 1.25]]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => log::warn!("argumento ignorado: {other}"),
        }
    }
    args
}

/// Ativa um layout de teclado na thread da janela.
#[cfg(windows)]
fn load_keyboard(id: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn LoadKeyboardLayoutW(id: *const u16, flags: u32) -> *mut std::ffi::c_void;
    }
    const KLF_ACTIVATE: u32 = 1;
    let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` termina em zero e vive até o fim da chamada.
    if unsafe { LoadKeyboardLayoutW(wide.as_ptr(), KLF_ACTIVATE) }.is_null() {
        log::warn!("não consegui ativar o teclado {id}");
    }
}

#[cfg(not(windows))]
fn load_keyboard(_id: &str) {}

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
    tree: Tree,
    sessions: HashMap<NodeId, Session>,
    theme: Theme,
    focused: bool,
    selecting: bool,
    mouse: (f64, f64),
}

impl State {
    fn active(&self) -> Option<&Session> {
        self.tree.active.and_then(|id| self.sessions.get(&id))
    }

    fn resize_all(&mut self) {
        let grid = self.renderer.grid_size();
        for s in self.sessions.values_mut() {
            s.resize(grid);
        }
        self.window.request_redraw();
    }

    fn update_title(&self) {
        let label = self
            .tree
            .active
            .and_then(|id| self.tree.get(id))
            .map(|n| n.label());
        match label {
            Some(l) => self.window.set_title(&format!("{l} — DogTerm")),
            None => self.window.set_title("DogTerm"),
        }
    }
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
    fn saves_tree(&self) -> bool {
        self.args.screenshot.is_none() && self.args.command.is_none() && self.config.restaurar
    }

    /// Abre uma farejada nova (filha de `parent`, ou raiz) e a torna ativa.
    fn open(
        &mut self,
        parent: Option<NodeId>,
        cwd: Option<PathBuf>,
        command: Option<(String, Vec<String>)>,
    ) {
        let Some(state) = &mut self.state else { return };
        let id = state.tree.add(parent, cwd.clone());
        let grid = state.renderer.grid_size();
        match Session::spawn(&self.config, id, grid, self.proxy.clone(), command, cwd) {
            Ok(session) => {
                state.sessions.insert(id, session);
            }
            Err(e) => {
                log::error!("não consegui abrir o shell: {e}");
                state.tree.remove(id);
            }
        }
        state.update_title();
        state.window.request_redraw();
    }

    fn close(&mut self, id: NodeId, event_loop: &ActiveEventLoop) {
        let Some(state) = &mut self.state else { return };
        state.sessions.remove(&id);
        state.tree.remove(id);
        if state.tree.is_empty() {
            if self.args.screenshot.is_none() {
                event_loop.exit();
            }
            return;
        }
        state.update_title();
        state.window.request_redraw();
    }

    fn copy_selection(&mut self) -> bool {
        let Some(session) = self.state.as_ref().and_then(|s| s.active()) else {
            return false;
        };
        let text = session.term.lock().selection_to_string();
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
        let Some(session) = self.state.as_ref().and_then(|s| s.active()) else {
            return;
        };
        let bracketed = session
            .term
            .lock()
            .mode()
            .contains(TermMode::BRACKETED_PASTE);
        session.write(input::paste_bytes(&text, bracketed));
    }

    fn save_tree(&self) {
        let (Some(state), Some(path)) = (&self.state, Config::farejadas_path()) else {
            return;
        };
        if self.saves_tree() && !state.tree.is_empty() {
            if let Err(e) = state.tree.save(&path) {
                log::warn!("não consegui salvar as farejadas: {e}");
            }
        }
    }

    /// Atalhos do DogTerm. Devolve `true` se a tecla foi usada.
    fn shortcut(&mut self, key: &Key, event_loop: &ActiveEventLoop) -> bool {
        let mods = self.modifiers;
        if mods.control_key() && !mods.alt_key() {
            if let Key::Named(NamedKey::Tab) = key {
                if let Some(state) = &mut self.state {
                    state.tree.cycle(if mods.shift_key() { -1 } else { 1 });
                    state.update_title();
                    state.window.request_redraw();
                }
                return true;
            }
        }
        let ctrl_shift = mods.control_key() && mods.shift_key() && !mods.alt_key();
        if !ctrl_shift {
            return false;
        }
        let Key::Character(c) = key else { return false };
        let active = self.state.as_ref().and_then(|s| s.tree.active);
        let active_cwd = active.and_then(|id| self.state.as_ref()?.tree.get(id)?.cwd.clone());
        match c.to_lowercase().as_str() {
            "c" => {
                self.copy_selection();
            }
            "v" => self.paste(),
            "t" => self.open(active, active_cwd, None),
            "n" => self.open(None, active_cwd, None),
            "w" => {
                if let Some(id) = active {
                    self.close(id, event_loop);
                }
            }
            "b" => {
                if let Some(state) = &mut self.state {
                    state.renderer.sidebar_visible = !state.renderer.sidebar_visible;
                    state.resize_all();
                }
            }
            _ => return false,
        }
        true
    }

    /// Árvore de exemplo para as capturas do CI.
    fn open_demo(&mut self) {
        let base = std::env::current_dir().ok();
        let Some(root) = self.state.as_ref().and_then(|s| s.tree.active) else {
            return;
        };
        self.open(Some(root), base.as_ref().map(|b| b.join("src")), None);
        let child = self.state.as_ref().and_then(|s| s.tree.active);
        self.open(child, base.as_ref().map(|b| b.join("docs")), None);
        let parent_dir = base
            .as_ref()
            .and_then(|b| b.parent().map(|p| p.to_path_buf()));
        self.open(None, parent_dir, None);
        if let Some(state) = &mut self.state {
            state.tree.active = Some(root);
            state.update_title();
        }
    }

    fn with_active<R>(&self, f: impl FnOnce(&State, &Session) -> R) -> Option<R> {
        let state = self.state.as_ref()?;
        let session = state.active()?;
        Some(f(state, session))
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("DogTerm")
            .with_inner_size(LogicalSize::new(1100.0, 640.0))
            .with_min_inner_size(LogicalSize::new(480.0, 240.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("criar janela"));
        let theme = self.config.theme(window.theme());
        window.set_theme(Some(match theme.mode {
            theme::Mode::Dark => winit::window::Theme::Dark,
            theme::Mode::Light => winit::window::Theme::Light,
        }));

        let mut renderer = pollster::block_on(Renderer::new(
            window.clone(),
            event_loop.owned_display_handle(),
            self.config.fonte.as_deref(),
            self.config.tamanho_fonte,
        ));
        if let Some(scale) = self.args.scale {
            renderer.set_scale(scale);
        }
        self.state = Some(State {
            window: window.clone(),
            renderer,
            tree: Tree::default(),
            sessions: HashMap::new(),
            theme,
            focused: true,
            selecting: false,
            mouse: (0.0, 0.0),
        });

        // Reabre as farejadas da última vez, cada uma na sua pasta.
        let saved = Config::farejadas_path()
            .filter(|_| self.saves_tree())
            .and_then(|p| Tree::load(&p))
            .filter(|t| !t.is_empty());
        if let Some(saved) = saved {
            let state = self.state.as_mut().expect("estado criado acima");
            let grid = state.renderer.grid_size();
            state.tree = saved;
            for node in state.tree.nodes.clone() {
                let spawned = Session::spawn(
                    &self.config,
                    node.id,
                    grid,
                    self.proxy.clone(),
                    None,
                    node.cwd.clone(),
                );
                match spawned {
                    Ok(s) => {
                        state.sessions.insert(node.id, s);
                    }
                    Err(e) => {
                        log::warn!("não consegui reabrir a farejada {}: {e}", node.id);
                        state.tree.remove(node.id);
                    }
                }
            }
        }
        if self.state.as_ref().is_none_or(|s| s.tree.is_empty()) {
            let command = self.args.command.as_deref().map(command_for);
            self.open(None, None, command);
        }
        if self.args.demo_farejadas {
            self.open_demo();
        }

        if let Some(path) = &self.args.screenshot {
            log::info!("captura em {} ms -> {}", self.args.delay_ms, path.display());
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                self.started + Duration::from_millis(self.args.delay_ms),
            ));
        }
        if let Some(state) = &self.state {
            state.update_title();
        }
        window.request_redraw();
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        if !matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            return;
        }
        let (Some(path), Some(state)) = (self.args.screenshot.clone(), self.state.as_mut()) else {
            return;
        };
        let rows = state.tree.rows();
        let Some(session) = state.tree.active.and_then(|id| state.sessions.get(&id)) else {
            return;
        };
        let term = session.term.lock();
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
        let tree: Vec<String> = rows
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth), r.label))
            .collect();
        let sidebar = Sidebar { rows: &rows };
        let result = state
            .renderer
            .screenshot(&*term, &state.theme, &sidebar, &path);
        let faint = match &result {
            Ok(cells) => cells
                .iter()
                .map(|c| {
                    format!(
                        "{:?} linha {} coluna {}: {:.2}",
                        c.c, c.row, c.col, c.contrast
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Err(e) => format!("falha na captura: {e}"),
        };
        let info = format!(
            "GPU: {}\nfonte: {}\ncelula: {}x{}\nfarejadas:\n{}\n\n{}\n\nletras ilegiveis:\n{}\n",
            state.renderer.adapter_info,
            state.renderer.font_family(),
            state.renderer.cell_width,
            state.renderer.cell_height,
            tree.join("\n"),
            text,
            faint
        );
        let _ = std::fs::write(path.with_extension("txt"), info);
        match result {
            Ok(_) => println!(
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
        let Some(state) = &mut self.state else { return };
        let (id, event) = match event {
            UserEvent::Cwd(id, path) => {
                if let Some(node) = state.tree.get_mut(id) {
                    node.cwd = Some(path);
                }
                state.update_title();
                state.window.request_redraw();
                return;
            }
            UserEvent::Term(id, event) => (id, event),
        };
        let is_active = state.tree.active == Some(id);
        match event {
            TermEvent::Wakeup | TermEvent::MouseCursorDirty | TermEvent::CursorBlinkingChange => {
                if is_active {
                    state.window.request_redraw()
                }
            }
            TermEvent::Title(title) => {
                if let Some(node) = state.tree.get_mut(id) {
                    node.title = Some(title);
                }
                state.update_title();
                state.window.request_redraw();
            }
            TermEvent::ResetTitle => {
                if let Some(node) = state.tree.get_mut(id) {
                    node.title = None;
                }
                state.update_title();
                state.window.request_redraw();
            }
            TermEvent::Exit | TermEvent::ChildExit(_) => {
                if self.args.screenshot.is_none() {
                    self.close(id, event_loop);
                }
            }
            TermEvent::Bell => {}
            other => {
                let Some(session) = state.sessions.get(&id) else {
                    return;
                };
                match other {
                    TermEvent::PtyWrite(text) => session.write(text.into_bytes()),
                    TermEvent::ClipboardStore(_, text) => {
                        if let Some(cb) = self.clipboard.as_mut() {
                            let _ = cb.set_text(text);
                        }
                    }
                    TermEvent::ClipboardLoad(_, format) => {
                        if let Some(text) =
                            self.clipboard.as_mut().and_then(|cb| cb.get_text().ok())
                        {
                            session.write(format(&text).into_bytes());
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
                        session.write(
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
                        session.write(format(size).into_bytes());
                    }
                    _ => {}
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.save_tree();
                event_loop.exit();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Resized(size) => {
                let Some(state) = &mut self.state else { return };
                state.renderer.resize(size.width, size.height);
                state.resize_all();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let Some(state) = &mut self.state else { return };
                state.renderer.set_scale(scale_factor as f32);
                state.resize_all();
            }
            WindowEvent::ThemeChanged(system) => {
                let theme = self.config.theme(Some(system));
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
                let rows = state.tree.rows();
                let Some(session) = state.tree.active.and_then(|id| state.sessions.get(&id)) else {
                    return;
                };
                let term = session.term.lock();
                let sidebar = Sidebar { rows: &rows };
                state
                    .renderer
                    .render(&*term, &state.theme, state.focused, &sidebar);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if self.shortcut(&event.logical_key, event_loop) {
                    return;
                }
                let mods = self.modifiers;
                if mods.control_key() && !mods.shift_key() {
                    if let Key::Character(c) = &event.logical_key {
                        let delta = match c.as_str() {
                            "=" | "+" => Some(1.0),
                            "-" => Some(-1.0),
                            _ => None,
                        };
                        if let (Some(d), Some(state)) = (delta, self.state.as_mut()) {
                            state.renderer.change_font_size(d);
                            state.resize_all();
                            return;
                        }
                    }
                }
                self.with_active(|state, session| {
                    if mods.shift_key() && !mods.control_key() {
                        let scroll = match event.logical_key {
                            Key::Named(NamedKey::PageUp) => Some(Scroll::PageUp),
                            Key::Named(NamedKey::PageDown) => Some(Scroll::PageDown),
                            _ => None,
                        };
                        if let Some(s) = scroll {
                            session.term.lock().scroll_display(s);
                            state.window.request_redraw();
                            return;
                        }
                    }
                    let app_cursor = session.term.lock().mode().contains(TermMode::APP_CURSOR);
                    if let Some(bytes) = input::key_to_bytes(&event, mods, app_cursor) {
                        {
                            let mut term = session.term.lock();
                            term.scroll_display(Scroll::Bottom);
                            term.selection = None;
                        }
                        session.write(bytes);
                    }
                });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.with_active(|state, session| {
                    if state.renderer.in_sidebar(state.mouse.0) {
                        return;
                    }
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => (y * 3.0) as i32,
                        MouseScrollDelta::PixelDelta(p) => {
                            (p.y / state.renderer.cell_height as f64) as i32
                        }
                    };
                    if lines == 0 {
                        return;
                    }
                    let mut term = session.term.lock();
                    if term.mode().contains(TermMode::ALT_SCREEN)
                        && term.mode().contains(TermMode::ALTERNATE_SCROLL)
                    {
                        let seq: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
                        let bytes = seq.repeat(lines.unsigned_abs() as usize);
                        drop(term);
                        session.write(bytes);
                    } else {
                        term.scroll_display(Scroll::Delta(lines));
                        drop(term);
                        state.window.request_redraw();
                    }
                });
            }
            WindowEvent::CursorMoved { position, .. } => {
                let Some(state) = &mut self.state else { return };
                state.mouse = (position.x, position.y);
                if state.selecting {
                    self.with_active(|state, session| {
                        let (row, col, right) = state.renderer.cell_at(position.x, position.y);
                        let mut term = session.term.lock();
                        let offset = term.grid().display_offset();
                        let point = viewport_to_point(row, col, offset);
                        if let Some(sel) = term.selection.as_mut() {
                            sel.update(point, if right { Side::Right } else { Side::Left });
                        }
                        drop(term);
                        state.window.request_redraw();
                    });
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => match (button, button_state) {
                (MouseButton::Left, ElementState::Pressed) => {
                    let Some(state) = &mut self.state else { return };
                    let (x, y) = state.mouse;
                    if state.renderer.in_sidebar(x) {
                        let rows = state.tree.rows();
                        if let Some(row) = state
                            .renderer
                            .sidebar_row_at(x, y)
                            .and_then(|i| rows.get(i))
                        {
                            state.tree.active = Some(row.id);
                            state.update_title();
                            state.window.request_redraw();
                        }
                        return;
                    }
                    let started = self.with_active(|state, session| {
                        let (row, col, right) = state.renderer.cell_at(x, y);
                        let mut term = session.term.lock();
                        let offset = term.grid().display_offset();
                        let point = viewport_to_point(row, col, offset);
                        let side = if right { Side::Right } else { Side::Left };
                        term.selection = Some(Selection::new(SelectionType::Simple, point, side));
                        drop(term);
                        state.window.request_redraw();
                    });
                    if let (Some(()), Some(state)) = (started, self.state.as_mut()) {
                        state.selecting = true;
                    }
                }
                (MouseButton::Left, ElementState::Released) => {
                    if let Some(state) = &mut self.state {
                        state.selecting = false;
                    }
                }
                (MouseButton::Middle, ElementState::Pressed) => {
                    // Clique do meio numa farejada fecha ela, como numa aba.
                    let target = self.state.as_ref().and_then(|s| {
                        let rows = s.tree.rows();
                        let i = s.renderer.sidebar_row_at(s.mouse.0, s.mouse.1)?;
                        rows.get(i).map(|r| r.id)
                    });
                    if let Some(id) = target {
                        self.close(id, event_loop);
                    }
                }
                (MouseButton::Right, ElementState::Pressed) => {
                    if self
                        .state
                        .as_ref()
                        .is_some_and(|s| s.renderer.in_sidebar(s.mouse.0))
                    {
                        return;
                    }
                    // Como no Windows Terminal: copia se houver seleção, senão cola.
                    if self.copy_selection() {
                        self.with_active(|state, session| {
                            session.term.lock().selection = None;
                            state.window.request_redraw();
                        });
                    } else {
                        self.paste();
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_tree();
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

    if let Some(id) = &args.keyboard {
        load_keyboard(id);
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
