#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! DogTerm: terminal moderno para Windows, Linux e macOS.
#![allow(clippy::collapsible_if)]

mod cli;
mod config;
mod farejadas;
mod input;
mod mouse;
mod osc;
mod platform;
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
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{UserAttentionType, Window, WindowId};

use cli::Args;
use config::Config;
use farejadas::{NodeId, Tree};
use renderer::{Renderer, Ui, viewport_to_point};
use terminal::{Session, UserEvent};
use theme::Theme;

/// Intervalo máximo entre cliques de um clique duplo ou triplo.
const MULTI_CLICK: Duration = Duration::from_millis(400);

struct State {
    window: Arc<Window>,
    renderer: Renderer,
    tree: Tree,
    sessions: HashMap<NodeId, Session>,
    theme: Theme,
    focused: bool,
    selecting: bool,
    mouse: (f64, f64),
    /// Botão que o programa do terminal recebeu e ainda não foi solto.
    reported_button: Option<u8>,
    /// Última célula informada ao programa (linha, coluna).
    reported_cell: (usize, usize),
    last_click: Option<(Instant, (usize, usize), u8)>,
    /// Rolagem do touchpad que ainda não completou uma linha.
    scroll_rest: f64,
    preedit: String,
    fixed_title: Option<String>,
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

    /// Atualiza a pasta de uma farejada com a que o sistema informa.
    fn refresh_cwd(&mut self, id: NodeId) -> bool {
        let Some(cwd) = self.sessions.get(&id).and_then(|s| s.cwd()) else {
            return false;
        };
        match self.tree.get_mut(id) {
            Some(node) if node.cwd.as_ref() != Some(&cwd) => {
                node.cwd = Some(cwd);
                true
            }
            _ => false,
        }
    }

    /// Modo do mouse pedido pelo programa; Shift devolve o mouse ao DogTerm.
    fn mouse_mode(&self, mods: ModifiersState) -> Option<TermMode> {
        let mode = *self.active()?.term.lock().mode();
        (mode.intersects(TermMode::MOUSE_MODE) && !mods.shift_key()).then_some(mode)
    }

    /// Diz ao sistema onde está o cursor, para o método de entrada abrir ao lado dele.
    fn update_ime_area(&self) {
        let Some(session) = self.active() else { return };
        let point = session.term.lock().grid().cursor.point;
        let (x, y) = self
            .renderer
            .cell_origin(point.line.0.max(0) as usize, point.column.0);
        self.window.set_ime_cursor_area(
            PhysicalPosition::new(x, y),
            PhysicalSize::new(self.renderer.cell_width, self.renderer.cell_height),
        );
    }

    fn update_title(&self) {
        if let Some(title) = &self.fixed_title {
            self.window.set_title(title);
            return;
        }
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
    /// Trava da árvore salva: só a primeira janela restaura e salva as farejadas.
    tree_lock: Option<std::fs::File>,
}

/// `None` se outra janela do DogTerm já cuida da árvore salva.
fn lock_tree() -> Option<std::fs::File> {
    let path = Config::farejadas_path()?.with_extension("lock");
    std::fs::create_dir_all(path.parent()?).ok()?;
    let file = std::fs::File::create(path).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

impl App {
    fn saves_tree(&self) -> bool {
        self.tree_lock.is_some()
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
        self.save_tree();
    }

    fn close(&mut self, id: NodeId, event_loop: &ActiveEventLoop) {
        let Some(state) = &mut self.state else { return };
        state.sessions.remove(&id);
        state.tree.remove(id);
        if state.tree.is_empty() {
            // Fechou tudo de propósito: a próxima vez começa do zero.
            if let Some(path) = Config::farejadas_path().filter(|_| self.saves_tree()) {
                let _ = std::fs::remove_file(path);
            }
            if self.args.screenshot.is_none() {
                event_loop.exit();
            }
            return;
        }
        state.update_title();
        state.window.request_redraw();
        self.save_tree();
    }

    /// Texto selecionado também vai para a seleção primária do Linux (clique do meio cola).
    #[cfg(target_os = "linux")]
    fn copy_primary(&mut self) {
        use arboard::{LinuxClipboardKind, SetExtLinux};
        let text = self.with_active(|_, s| s.term.lock().selection_to_string());
        if let (Some(Some(text)), Some(cb)) = (text, self.clipboard.as_mut()) {
            if !text.is_empty() {
                let _ = cb.set().clipboard(LinuxClipboardKind::Primary).text(text);
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn paste_primary(&mut self) {
        use arboard::{GetExtLinux, LinuxClipboardKind};
        let text = self
            .clipboard
            .as_mut()
            .and_then(|cb| cb.get().clipboard(LinuxClipboardKind::Primary).text().ok());
        if let Some(text) = text {
            self.paste_text(&text);
        }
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
        self.paste_text(&text);
    }

    fn paste_text(&self, text: &str) {
        let Some(session) = self.state.as_ref().and_then(|s| s.active()) else {
            return;
        };
        let bracketed = session
            .term
            .lock()
            .mode()
            .contains(TermMode::BRACKETED_PASTE);
        session.write(input::paste_bytes(text, bracketed));
    }

    fn save_tree(&mut self) {
        if !self.saves_tree() {
            return;
        }
        let (Some(state), Some(path)) = (&mut self.state, Config::farejadas_path()) else {
            return;
        };
        let ids: Vec<NodeId> = state.sessions.keys().copied().collect();
        for id in ids {
            state.refresh_cwd(id);
        }
        if !state.tree.is_empty() {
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
        // Ctrl+Insert e Shift+Insert: é o que o Omarchy envia em Super+C e Super+V.
        if let Key::Named(NamedKey::Insert) = key {
            if mods == ModifiersState::CONTROL {
                self.copy_selection();
                return true;
            }
            if mods == ModifiersState::SHIFT {
                self.paste();
                return true;
            }
        }
        let command = if cfg!(target_os = "macos") {
            mods.super_key() && !mods.control_key() && !mods.alt_key()
        } else {
            mods.control_key() && mods.shift_key() && !mods.alt_key()
        };
        let Key::Character(c) = key else { return false };
        let zoom_mod = if cfg!(target_os = "macos") {
            command
        } else {
            mods.control_key() && !mods.alt_key()
        };
        if zoom_mod {
            if let Some(state) = &mut self.state {
                match c.as_str() {
                    "=" | "+" => state.renderer.change_font_size(1.0),
                    // Ctrl+Shift+- é o desfazer do bash e do emacs (Ctrl+_).
                    "-" => state.renderer.change_font_size(-1.0),
                    "0" => state.renderer.reset_font_size(),
                    _ => return command && self.command_key(c, event_loop),
                }
                state.resize_all();
                return true;
            }
        }
        command && self.command_key(c, event_loop)
    }

    /// Atalhos com Ctrl+Shift (Cmd no macOS).
    fn command_key(&mut self, c: &str, event_loop: &ActiveEventLoop) -> bool {
        let active = self.state.as_ref().and_then(|s| s.tree.active);
        if let (Some(id), Some(state)) = (active, self.state.as_mut()) {
            state.refresh_cwd(id);
        }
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
                    state.renderer.toggle_sidebar();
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
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            // Vale para o app_id do Wayland e para o WM_CLASS do X11.
            attrs.with_name(self.args.app_id.as_deref().unwrap_or("dogterm"), "dogterm")
        };
        let window = Arc::new(event_loop.create_window(attrs).expect("criar janela"));
        let theme = self.config.theme(window.theme());
        // No macOS, fixar o tema impediria a janela de acompanhar o sistema.
        if !(cfg!(target_os = "macos") && self.config.follows_system()) {
            window.set_theme(Some(theme.window_theme()));
        }
        // Teclas mortas no macOS e métodos de entrada no Linux.
        window.set_ime_allowed(!cfg!(windows));

        let mut renderer = pollster::block_on(Renderer::new(
            window.clone(),
            event_loop.owned_display_handle(),
            self.config.fonte.as_deref(),
            self.config.tamanho_fonte,
        ));
        // Uma janela aberta para um só programa (btop, lazydocker) não precisa da árvore.
        if self.args.command.is_some() && self.args.screenshot.is_none() {
            renderer.show_sidebar(false);
        }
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
            reported_button: None,
            reported_cell: (0, 0),
            last_click: None,
            scroll_rest: 0.0,
            preedit: String::new(),
            fixed_title: self.args.title.clone(),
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
        let empty = self.state.as_ref().is_none_or(|s| s.tree.is_empty());
        let wanted = self.args.working_directory.take();
        if empty {
            let cwd = wanted.or_else(platform::initial_dir);
            let command = self.args.command.take();
            self.open(None, cwd, command);
        } else if let (Some(dir), Some(state)) = (wanted, self.state.as_mut()) {
            // Pediram uma pasta: usa a farejada que já está nela, ou abre outra.
            match state
                .tree
                .nodes
                .iter()
                .find(|n| n.cwd.as_ref() == Some(&dir))
            {
                Some(node) => state.tree.active = Some(node.id),
                None => self.open(None, Some(dir), None),
            }
        }
        if self.state.as_ref().is_none_or(|s| s.tree.is_empty()) {
            // Sem sessão não há o que mostrar, e a janela ficaria aberta e vazia.
            event_loop.exit();
            return;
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
        let ui = Ui {
            rows: &rows,
            focused: true,
            preedit: "",
        };
        let result = state.renderer.screenshot(&*term, &state.theme, &ui, &path);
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
            UserEvent::SystemTheme => {
                // Quando o próprio sistema informa claro ou escuro, `ThemeChanged` cuida disso.
                state.theme = self.config.theme(None);
                state.window.set_theme(Some(state.theme.window_theme()));
                state.window.request_redraw();
                return;
            }
            // No SSH, o shell remoto anuncia pastas que não existem aqui.
            UserEvent::Cwd(_, path) if cfg!(unix) && !path.is_dir() => return,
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
            TermEvent::Bell => {
                if !state.focused {
                    state
                        .window
                        .request_user_attention(Some(UserAttentionType::Informational));
                }
            }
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
                    if let Some(session) = state.active() {
                        let wants = session.term.lock().mode().contains(TermMode::FOCUS_IN_OUT);
                        if wants {
                            session.write(if focused { "\x1b[I" } else { "\x1b[O" }.as_bytes());
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(state) = &mut self.state else { return };
                if state.tree.active.is_some_and(|id| state.refresh_cwd(id)) {
                    state.update_title();
                }
                let rows = state.tree.rows();
                let Some(session) = state.tree.active.and_then(|id| state.sessions.get(&id)) else {
                    return;
                };
                let term = session.term.lock();
                let ui = Ui {
                    rows: &rows,
                    focused: state.focused,
                    preedit: &state.preedit,
                };
                state.renderer.render(&*term, &state.theme, &ui);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if self.shortcut(&event.logical_key, event_loop) {
                    return;
                }
                let mods = self.modifiers;
                // Combinações com Super/Cmd são do sistema, não do shell.
                if mods.super_key() {
                    return;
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
            WindowEvent::Ime(ime) => {
                let Some(state) = &mut self.state else { return };
                match ime {
                    Ime::Enabled => state.update_ime_area(),
                    Ime::Preedit(text, _) => {
                        state.preedit = text;
                        state.update_ime_area();
                    }
                    Ime::Commit(text) => {
                        state.preedit.clear();
                        if let Some(session) = state.active() {
                            session.term.lock().scroll_display(Scroll::Bottom);
                            session.write(text.into_bytes());
                        }
                    }
                    Ime::Disabled => state.preedit.clear(),
                }
                state.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let mods = self.modifiers;
                let Some(state) = &mut self.state else { return };
                if state.renderer.in_sidebar(state.mouse.0) {
                    return;
                }
                // O touchpad manda frações de linha: soma até completar uma.
                state.scroll_rest += match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64 * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y / state.renderer.cell_height as f64,
                };
                let lines = state.scroll_rest.trunc() as i32;
                state.scroll_rest -= lines as f64;
                if lines == 0 {
                    return;
                }
                let mouse_mode = state.mouse_mode(mods);
                self.with_active(|state, session| {
                    if let Some(mode) = mouse_mode {
                        let (row, col, _) = state.renderer.cell_at(state.mouse.0, state.mouse.1);
                        let code = if lines > 0 {
                            mouse::WHEEL_UP
                        } else {
                            mouse::WHEEL_DOWN
                        };
                        // Uma volta da roda são 3 linhas, e o programa espera 1 evento por volta.
                        let events = match delta {
                            MouseScrollDelta::LineDelta(..) => (lines.unsigned_abs() / 3).max(1),
                            MouseScrollDelta::PixelDelta(_) => lines.unsigned_abs(),
                        };
                        if let Some(bytes) =
                            mouse::report(mode, code, mouse::Action::Press, (row, col), mods)
                        {
                            session.write(bytes.repeat(events as usize));
                        }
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
                let (row, col, _) = state.renderer.cell_at(position.x, position.y);
                let over_grid =
                    state.reported_button.is_some() || !state.renderer.in_sidebar(position.x);
                if !state.selecting && over_grid && state.reported_cell != (row, col) {
                    state.reported_cell = (row, col);
                    let code = state.reported_button.unwrap_or(mouse::NO_BUTTON);
                    let report = state.mouse_mode(self.modifiers).and_then(|mode| {
                        mouse::report(mode, code, mouse::Action::Move, (row, col), self.modifiers)
                    });
                    if let (Some(bytes), Some(session)) = (report, state.active()) {
                        session.write(bytes);
                    }
                }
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
            } => {
                if self.report_button(button, button_state) {
                    return;
                }
                self.mouse_button(button, button_state, event_loop);
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_tree();
    }
}

impl App {
    /// Entrega o clique ao programa do terminal, se ele pediu o mouse.
    fn report_button(&mut self, button: MouseButton, button_state: ElementState) -> bool {
        let mods = self.modifiers;
        let (Some(code), Some(state)) = (mouse::button_code(button), &mut self.state) else {
            return false;
        };
        let (x, y) = state.mouse;
        let (row, col, _) = state.renderer.cell_at(x, y);
        let (mode, action) = match button_state {
            ElementState::Pressed => {
                if state.renderer.in_sidebar(x) {
                    return false;
                }
                let Some(mode) = state.mouse_mode(mods) else {
                    return false;
                };
                state.reported_button = Some(code);
                (mode, mouse::Action::Press)
            }
            ElementState::Released => {
                if state.reported_button != Some(code) {
                    return false;
                }
                state.reported_button = None;
                let Some(session) = state.active() else {
                    return true;
                };
                let mode = *session.term.lock().mode();
                (mode, mouse::Action::Release)
            }
        };
        state.reported_cell = (row, col);
        if let Some(bytes) = mouse::report(mode, code, action, (row, col), mods) {
            if let Some(session) = state.active() {
                session.write(bytes);
            }
        }
        true
    }

    /// Cliques que são do próprio DogTerm: barra lateral, seleção, copiar e colar.
    fn mouse_button(
        &mut self,
        button: MouseButton,
        button_state: ElementState,
        event_loop: &ActiveEventLoop,
    ) {
        match (button, button_state) {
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
                let (row, col, _) = state.renderer.cell_at(x, y);
                let now = Instant::now();
                let clicks = match state.last_click {
                    Some((at, cell, n)) if cell == (row, col) && now - at < MULTI_CLICK => {
                        n % 3 + 1
                    }
                    _ => 1,
                };
                state.last_click = Some((now, (row, col), clicks));
                // Clique duplo seleciona a palavra; triplo, a linha.
                let kind = match clicks {
                    1 => SelectionType::Simple,
                    2 => SelectionType::Semantic,
                    _ => SelectionType::Lines,
                };
                let started = self.with_active(|state, session| {
                    let (row, col, right) = state.renderer.cell_at(x, y);
                    let mut term = session.term.lock();
                    let offset = term.grid().display_offset();
                    let point = viewport_to_point(row, col, offset);
                    let side = if right { Side::Right } else { Side::Left };
                    term.selection = Some(Selection::new(kind, point, side));
                    drop(term);
                    state.window.request_redraw();
                });
                if let (Some(()), Some(state)) = (started, self.state.as_mut()) {
                    state.selecting = true;
                }
            }
            (MouseButton::Left, ElementState::Released) => {
                let Some(state) = &mut self.state else { return };
                if std::mem::take(&mut state.selecting) {
                    #[cfg(target_os = "linux")]
                    self.copy_primary();
                }
            }
            (MouseButton::Middle, ElementState::Pressed) => {
                #[cfg(target_os = "linux")]
                if self
                    .state
                    .as_ref()
                    .is_some_and(|s| !s.renderer.in_sidebar(s.mouse.0))
                {
                    self.paste_primary();
                    return;
                }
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
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = cli::parse(std::env::args().skip(1));
    if args.version {
        println!("DogTerm {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.help {
        println!("DogTerm {}\n\n{}", env!("CARGO_PKG_VERSION"), cli::HELP);
        return;
    }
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
    let theme_proxy = event_loop.create_proxy();
    platform::watch_omarchy(move |_| theme_proxy.send_event(UserEvent::SystemTheme).is_ok());
    let keeps_tree = args.screenshot.is_none() && args.command.is_none() && config.restaurar;
    let mut app = App {
        config,
        args,
        proxy,
        state: None,
        modifiers: ModifiersState::empty(),
        started: Instant::now(),
        clipboard: arboard::Clipboard::new().ok(),
        tree_lock: keeps_tree.then(lock_tree).flatten(),
    };
    event_loop.run_app(&mut app).expect("executar o DogTerm");
}
