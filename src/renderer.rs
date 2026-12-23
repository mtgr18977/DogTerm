//! Renderização na GPU: retângulos (fundo das células, cursor, seleção) + texto com glyphon.

use std::sync::Arc;

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor};
use glyphon::{
    Attrs, Buffer, Cache, Color as GColor, Family, FontSystem, Metrics, Resolution, Shaping, Style,
    SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight, Wrap,
};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::farejadas::Row;
use crate::platform;
use crate::terminal::GridSize;
use crate::theme::{Rgb, Theme};

const PADDING: f32 = 10.0;
const SIDEBAR_WIDTH: f32 = 220.0;
/// Numa janela mais estreita que isto a barra lateral se esconde sozinha.
const SIDEBAR_MIN_WINDOW: f32 = 620.0;

/// O que muda na interface de um quadro para outro, fora o terminal.
pub struct Ui<'a> {
    /// Linhas da barra lateral de Farejadas.
    pub rows: &'a [Row],
    pub focused: bool,
    /// Texto ainda em composição (tecla morta no macOS, método de entrada no Linux).
    pub preedit: &'a str,
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: [f32; 4],
}

/// Um trecho de texto de uma linha com a mesma cor e estilo.
#[derive(Clone, PartialEq)]
struct Span {
    text: String,
    color: Rgb,
    bold: bool,
    italic: bool,
}

/// Uma letra que quase não se distingue do fundo na imagem desenhada.
pub struct FaintCell {
    pub c: char,
    pub row: usize,
    pub col: usize,
    pub contrast: f32,
}

/// Abaixo disto, uma letra desenhada conta como ilegível nas capturas.
const FAINT_CONTRAST: f32 = 1.6;

/// Contraste mínimo entre letra e fundo (4,5:1, o piso da WCAG para texto comum).
const MIN_CONTRAST: f32 = 4.5;
/// Texto esmaecido, como as sugestões do PSReadLine, continua mais discreto.
const MIN_CONTRAST_DIM: f32 = 3.0;

/// Blocos, linhas e setas do Powerline são desenho: mudar a cor criaria emendas.
fn is_drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259F}' | '\u{E0B0}'..='\u{E0D7}' | '\u{1FB00}'..='\u{1FBFF}')
}

struct RectPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl RectPipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rect"),
            source: wgpu::ShaderSource::Wgsl(include_str!("rect.wgsl").into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("screen"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rect"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rect"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8 * 4,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            uniform,
            bind_group,
        }
    }

    fn instance_buffer(device: &wgpu::Device, rects: &[Rect]) -> Option<wgpu::Buffer> {
        if rects.is_empty() {
            return None;
        }
        let mut data: Vec<u8> = Vec::with_capacity(rects.len() * 32);
        for r in rects {
            for v in [
                r.x, r.y, r.w, r.h, r.color[0], r.color[1], r.color[2], r.color[3],
            ] {
                data.extend_from_slice(&v.to_ne_bytes());
            }
        }
        Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rects"),
                contents: &data,
                usage: wgpu::BufferUsages::VERTEX,
            }),
        )
    }
}

pub struct Renderer {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    rects: RectPipeline,

    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderer: TextRenderer,
    family: String,
    ui_family: String,
    rows: Vec<(Vec<Span>, Buffer)>,
    side_rows: Vec<(String, Buffer)>,
    /// Escolha do usuário; sem ela, a barra depende da largura da janela.
    sidebar: Option<bool>,

    pub scale: f32,
    font_size: f32,
    default_font_size: f32,
    pub cell_width: f32,
    pub cell_height: f32,
    pub adapter_info: String,

    window: Arc<Window>,
}

impl Renderer {
    pub async fn new(
        window: Arc<Window>,
        display: winit::event_loop::OwnedDisplayHandle,
        font: Option<&str>,
        font_size: f32,
    ) -> Self {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance
            .create_surface(window.clone())
            .expect("criar superfície");

        // GPU de verdade primeiro; WARP/software como plano B (útil no CI).
        let mut adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .ok();
        if adapter.is_none() {
            adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: true,
                    ..Default::default()
                })
                .await
                .ok();
        }
        let adapter = adapter.expect("nenhum adaptador gráfico encontrado");
        let info = adapter.get_info();
        let adapter_info = format!("{} ({:?})", info.name, info.backend);
        log::info!("GPU: {adapter_info}");

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .expect("criar dispositivo");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &surface_config);

        let font_system = FontSystem::new();
        let family = pick_font(&font_system, font);
        let ui_family = pick_ui_font(&font_system);
        log::info!("fonte: {family}");
        let swash_cache = SwashCache::new();
        let cache = Cache::new(&device);
        let viewport = Viewport::new(&device, &cache);
        let mut atlas = TextAtlas::new(&device, &queue, &cache, format);
        let text_renderer =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let rects = RectPipeline::new(&device, format);

        let scale = window.scale_factor() as f32;
        let mut renderer = Self {
            instance,
            device,
            queue,
            surface,
            surface_config,
            format,
            rects,
            font_system,
            swash_cache,
            viewport,
            atlas,
            text_renderer,
            family,
            ui_family,
            rows: Vec::new(),
            side_rows: Vec::new(),
            sidebar: None,
            scale,
            font_size,
            default_font_size: font_size,
            cell_width: 1.0,
            cell_height: 1.0,
            adapter_info,
            window,
        };
        renderer.measure_cell();
        renderer
    }

    fn metrics(&self) -> Metrics {
        let size = (self.font_size * self.scale).round();
        Metrics::new(size, self.cell_height)
    }

    /// Mede a largura de uma célula com a fonte escolhida.
    fn measure_cell(&mut self) {
        let size = (self.font_size * self.scale).round();
        self.cell_height = (size * 1.35).round();
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(size, self.cell_height));
        buffer.set_size(None, None);
        let attrs = Attrs::new().family(Family::Name(&self.family));
        buffer.set_text("MMMMMMMMMM", &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let width = buffer
            .layout_runs()
            .next()
            .map(|r| r.line_w / 10.0)
            .unwrap_or(size * 0.6);
        self.cell_width = width.max(1.0);
        self.rows.clear();
        self.side_rows.clear();
    }

    pub fn font_family(&self) -> &str {
        &self.family
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
        self.measure_cell();
    }

    pub fn change_font_size(&mut self, delta: f32) {
        self.font_size = (self.font_size + delta).clamp(8.0, 40.0);
        self.measure_cell();
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.surface_config.width = width.max(1);
        self.surface_config.height = height.max(1);
        self.surface.configure(&self.device, &self.surface_config);
    }

    /// Volta ao tamanho de fonte da configuração.
    pub fn reset_font_size(&mut self) {
        self.font_size = self.default_font_size;
        self.measure_cell();
    }

    pub fn padding(&self) -> f32 {
        (PADDING * self.scale).round()
    }

    fn sidebar_visible(&self) -> bool {
        let wide = self.surface_config.width as f32 >= SIDEBAR_MIN_WINDOW * self.scale;
        self.sidebar.unwrap_or(wide)
    }

    pub fn show_sidebar(&mut self, show: bool) {
        self.sidebar = Some(show);
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar = Some(!self.sidebar_visible());
    }

    pub fn sidebar_width(&self) -> f32 {
        if self.sidebar_visible() {
            (SIDEBAR_WIDTH * self.scale).round()
        } else {
            0.0
        }
    }

    fn side_row_height(&self) -> f32 {
        (self.cell_height * 1.5).round()
    }

    fn side_rows_top(&self) -> f32 {
        self.padding() + self.side_row_height() * 1.4
    }

    /// Linha da barra lateral sob o mouse (`None` fora dela ou no cabeçalho).
    pub fn sidebar_row_at(&self, x: f64, y: f64) -> Option<usize> {
        if x >= self.sidebar_width() as f64 {
            return None;
        }
        let y = y as f32 - self.side_rows_top();
        (y >= 0.0).then(|| (y / self.side_row_height()) as usize)
    }

    pub fn in_sidebar(&self, x: f64) -> bool {
        x < self.sidebar_width() as f64
    }

    pub fn grid_size(&self) -> GridSize {
        let pad = self.padding() * 2.0;
        let w = self.surface_config.width as f32 - pad - self.sidebar_width();
        let h = self.surface_config.height as f32 - pad;
        GridSize {
            columns: ((w / self.cell_width).floor() as usize).max(2),
            lines: ((h / self.cell_height).floor() as usize).max(1),
            cell_width: self.cell_width,
            cell_height: self.cell_height,
        }
    }

    /// Célula (linha da tela, coluna, lado direito?) sob uma posição do mouse.
    pub fn cell_at(&self, x: f64, y: f64) -> (usize, usize, bool) {
        let pad = self.padding() as f64;
        let cx = ((x - pad - self.sidebar_width() as f64) / self.cell_width as f64).max(0.0);
        let cy = ((y - pad) / self.cell_height as f64).max(0.0);
        let grid = self.grid_size();
        let (row, col) = (cy as usize, cx as usize);
        if col >= grid.columns {
            return (row.min(grid.lines - 1), grid.columns - 1, true);
        }
        (row.min(grid.lines - 1), col, cx.fract() > 0.5)
    }

    /// Canto superior esquerdo de uma célula, em pixels da janela.
    pub fn cell_origin(&self, row: usize, col: usize) -> (f32, f32) {
        let pad = self.padding();
        (
            self.sidebar_width() + pad + col as f32 * self.cell_width,
            pad + row as f32 * self.cell_height,
        )
    }

    /// Desenha um quadro na janela.
    pub fn render<T: EventListener>(&mut self, term: &Term<T>, theme: &Theme, ui: &Ui<'_>) {
        let frame = match self.surface.get_current_texture() {
            // Suboptimal ainda pode ser mostrado; o próximo Resized reconfigura.
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                self.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.surface_config);
                self.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = self.instance.create_surface(self.window.clone()).unwrap();
                self.surface.configure(&self.device, &self.surface_config);
                self.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Validation => panic!("erro de validação do wgpu"),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.draw(&view, term, theme, ui);
        self.window.pre_present_notify();
        self.queue.present(frame);
    }

    /// Desenha um quadro numa textura fora da tela e salva como PNG (usado pelo CI).
    /// Devolve as letras que estão na grade mas não aparecem na imagem.
    pub fn screenshot<T: EventListener>(
        &mut self,
        term: &Term<T>,
        theme: &Theme,
        ui: &Ui<'_>,
        path: &std::path::Path,
    ) -> Result<Vec<FaintCell>, String> {
        let (width, height) = (self.surface_config.width, self.surface_config.height);
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screenshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.draw(&view, term, theme, ui);

        let bytes_per_row = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screenshot"),
            size: (bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("poll: {e:?}"))?;

        let data = slice
            .get_mapped_range()
            .map_err(|e| format!("map: {e:?}"))?;
        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height {
            let start = (row * bytes_per_row) as usize;
            for px in data[start..start + (width * 4) as usize].as_chunks::<4>().0 {
                if bgra {
                    pixels.extend_from_slice(&[px[2], px[1], px[0], 255]);
                } else {
                    pixels.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
        drop(data);
        buffer.unmap();
        image::save_buffer(path, &pixels, width, height, image::ColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(self.faint_cells(term, &pixels))
    }

    /// Confere, pixel a pixel, se cada letra da grade foi mesmo desenhada.
    fn faint_cells<T: EventListener>(&self, term: &Term<T>, pixels: &[u8]) -> Vec<FaintCell> {
        let (width, height) = (
            self.surface_config.width as usize,
            self.surface_config.height as usize,
        );
        let left = self.sidebar_width() + self.padding();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let mut faint = Vec::new();
        for indexed in content.display_iter {
            let c = indexed.cell.c;
            let hidden =
                indexed.cell.flags.contains(Flags::HIDDEN) || indexed.cell.fg == indexed.cell.bg;
            if c.is_whitespace() || c == '\0' || hidden {
                continue;
            }
            let row = (indexed.point.line.0 + offset) as usize;
            let col = indexed.point.column.0;
            let x0 = (left + col as f32 * self.cell_width).round() as usize;
            let x1 = (left + (col + 1) as f32 * self.cell_width).round() as usize;
            let y0 = (self.padding() + row as f32 * self.cell_height) as usize;
            let y1 = y0 + self.cell_height as usize;
            let pixel = |x: usize, y: usize| {
                let i = (y * width + x) * 4;
                Rgb {
                    r: pixels[i],
                    g: pixels[i + 1],
                    b: pixels[i + 2],
                }
            };
            if x1 > width || y1 > height {
                continue;
            }
            let background = pixel(x0, y0);
            let contrast = (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .map(|(x, y)| pixel(x, y).contrast(background))
                .fold(1.0, f32::max);
            if contrast < FAINT_CONTRAST {
                faint.push(FaintCell {
                    c,
                    row,
                    col,
                    contrast,
                });
            }
        }
        faint
    }

    fn draw<T: EventListener>(
        &mut self,
        view: &wgpu::TextureView,
        term: &Term<T>,
        theme: &Theme,
        ui: &Ui<'_>,
    ) {
        let (width, height) = (self.surface_config.width, self.surface_config.height);
        let pad = self.padding();
        let side_w = self.sidebar_width();
        let left = side_w + pad;
        let (cw, ch) = (self.cell_width, self.cell_height);
        let focused = ui.focused;
        let content = term.renderable_content();
        let colors = content.colors;
        let offset = content.display_offset as i32;
        let lines = term.screen_lines();
        let selection = content.selection;
        let cursor = content.cursor;
        let cursor_line = cursor.point.line.0 + offset;

        let mut under: Vec<Rect> = Vec::new();
        let mut over: Vec<Rect> = Vec::new();
        let mut rows: Vec<Vec<Span>> = vec![Vec::new(); lines];
        let default_bg = resolve(AnsiColor::Named(NamedColor::Background), colors, theme);

        for indexed in content.display_iter {
            let cell = indexed.cell;
            let row = (indexed.point.line.0 + offset) as usize;
            let col = indexed.point.column.0;
            if row >= lines || cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let x = left + col as f32 * cw;
            let y = pad + row as f32 * ch;
            let wide = if cell.flags.contains(Flags::WIDE_CHAR) {
                2.0
            } else {
                1.0
            };

            let mut fg = resolve_fg(cell.fg, cell.flags, colors, theme);
            let mut bg = resolve(cell.bg, colors, theme);
            if cell.flags.contains(Flags::DIM) {
                fg = fg.mix(bg, 0.4);
            }
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let selected = selection.is_some_and(|s| s.contains(indexed.point));
            if selected {
                bg = theme.selection;
            }
            // O texto em composição aparece sobre a linha do cursor.
            let composing = (row as i32 == cursor_line)
                .then(|| col.checked_sub(cursor.point.column.0))
                .flatten()
                .and_then(|i| ui.preedit.chars().nth(i));
            let is_cursor = focused
                && composing.is_none()
                && cursor.shape == CursorShape::Block
                && row as i32 == cursor_line
                && col == cursor.point.column.0;
            if is_cursor {
                bg = theme.cursor;
                fg = theme.background;
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            // Branco no tema claro, cinza-escuro no escuro: sem isto, o que o
            // PSReadLine pinta com essas cores parece não ter sido digitado.
            // Letra e fundo pedidos com a mesma cor são texto escondido de propósito.
            if cell.fg != cell.bg && !is_drawing(cell.c) {
                let dim = cell.flags.contains(Flags::DIM);
                fg = fg.legible_on(bg, if dim { MIN_CONTRAST_DIM } else { MIN_CONTRAST });
            }
            if bg != default_bg {
                under.push(Rect {
                    x,
                    y,
                    w: cw * wide,
                    h: ch,
                    color: bg.to_linear(),
                });
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES) || composing.is_some() {
                let t = (self.scale).max(1.0).round();
                over.push(Rect {
                    x,
                    y: y + ch - 2.0 * t,
                    w: cw * wide,
                    h: t,
                    color: fg.to_linear(),
                });
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                let t = (self.scale).max(1.0).round();
                over.push(Rect {
                    x,
                    y: y + ch / 2.0,
                    w: cw * wide,
                    h: t,
                    color: fg.to_linear(),
                });
            }

            let c = match composing.unwrap_or(cell.c) {
                '\0' | '\t' => ' ',
                c => c,
            };
            let bold = cell.flags.contains(Flags::BOLD);
            let italic = cell.flags.contains(Flags::ITALIC);
            let spans = &mut rows[row];
            // Cada coluna precisa existir no texto da linha, inclusive espaços.
            let mut text = String::new();
            text.push(c);
            if let Some(zw) = cell.zerowidth() {
                text.extend(zw.iter());
            }
            match spans.last_mut() {
                Some(last) if last.color == fg && last.bold == bold && last.italic == italic => {
                    last.text.push_str(&text);
                }
                _ => spans.push(Span {
                    text,
                    color: fg,
                    bold,
                    italic,
                }),
            }
        }

        // Cursor fora do modo bloco (barra, sublinhado, contorno quando sem foco).
        if cursor.shape != CursorShape::Hidden && cursor_line >= 0 && (cursor_line as usize) < lines
        {
            let x = left + cursor.point.column.0 as f32 * cw;
            let y = pad + cursor_line as f32 * ch;
            let t = (2.0 * self.scale).round().max(1.0);
            let color = theme.cursor.to_linear();
            let shape = if focused {
                cursor.shape
            } else {
                CursorShape::HollowBlock
            };
            match shape {
                CursorShape::Beam => over.push(Rect {
                    x,
                    y,
                    w: t,
                    h: ch,
                    color,
                }),
                CursorShape::Underline => over.push(Rect {
                    x,
                    y: y + ch - t,
                    w: cw,
                    h: t,
                    color,
                }),
                CursorShape::HollowBlock => {
                    over.push(Rect {
                        x,
                        y,
                        w: cw,
                        h: t,
                        color,
                    });
                    over.push(Rect {
                        x,
                        y: y + ch - t,
                        w: cw,
                        h: t,
                        color,
                    });
                    over.push(Rect {
                        x,
                        y,
                        w: t,
                        h: ch,
                        color,
                    });
                    over.push(Rect {
                        x: x + cw - t,
                        y,
                        w: t,
                        h: ch,
                        color,
                    });
                }
                _ => {}
            }
        }

        // Atualiza só as linhas que mudaram (o shaping é a parte cara).
        let metrics = self.metrics();
        self.rows
            .resize_with(lines, || (Vec::new(), Buffer::new_empty(metrics)));
        for (i, spans) in rows.into_iter().enumerate() {
            let (cached, buffer) = &mut self.rows[i];
            if *cached == spans && buffer.metrics() == metrics {
                continue;
            }
            buffer.set_metrics(metrics);
            buffer.set_wrap(Wrap::None);
            buffer.set_monospace_width(Some(cw));
            buffer.set_size(None, Some(ch));
            let family = Family::Name(&self.family);
            let base = Attrs::new().family(family);
            let rich = spans.iter().map(|s| {
                let mut a = base
                    .clone()
                    .color(GColor::rgb(s.color.r, s.color.g, s.color.b));
                if s.bold {
                    a = a.weight(Weight::BOLD);
                }
                if s.italic {
                    a = a.style(Style::Italic);
                }
                (s.text.as_str(), a)
            });
            buffer.set_rich_text(rich, &base, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut self.font_system, false);
            *cached = spans;
        }

        // Barra lateral de Farejadas.
        let mut side_items: Vec<(String, Rgb, bool, f32, f32)> = Vec::new();
        if side_w > 0.0 {
            let rh = self.side_row_height();
            let s = self.scale;
            let accent = theme.highlight;
            under.insert(
                0,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: side_w,
                    h: height as f32,
                    color: theme.chrome.to_linear(),
                },
            );
            under.insert(
                1,
                Rect {
                    x: side_w - s.max(1.0).round(),
                    y: 0.0,
                    w: s.max(1.0).round(),
                    h: height as f32,
                    color: theme.chrome.mix(theme.muted, 0.25).to_linear(),
                },
            );
            let text_dy = ((rh - self.cell_height) / 2.0).round();
            side_items.push((
                "FAREJADAS".into(),
                theme.muted,
                true,
                16.0 * s,
                pad + text_dy,
            ));
            let top = self.side_rows_top();
            let indent = 14.0 * s;
            for (i, row) in ui.rows.iter().enumerate() {
                let y = top + i as f32 * rh;
                let x = 16.0 * s + row.depth as f32 * indent;
                if row.active {
                    under.push(Rect {
                        x: 6.0 * s,
                        y,
                        w: side_w - 12.0 * s,
                        h: rh,
                        color: theme.chrome.mix(accent, 0.18).to_linear(),
                    });
                    under.push(Rect {
                        x: 6.0 * s,
                        y: y + rh * 0.2,
                        w: (3.0 * s).round(),
                        h: rh * 0.6,
                        color: accent.to_linear(),
                    });
                }
                // Linhas-guia da árvore.
                for d in 0..row.depth {
                    under.push(Rect {
                        x: 16.0 * s + d as f32 * indent + 3.0 * s,
                        y,
                        w: s.max(1.0).round(),
                        h: rh,
                        color: theme.chrome.mix(theme.muted, 0.35).to_linear(),
                    });
                }
                let color = if row.active {
                    theme.foreground
                } else {
                    theme.foreground.mix(theme.muted, 0.5)
                };
                let bullet = if row.depth == 0 { "●  " } else { "└ " };
                side_items.push((
                    format!("{bullet}{}", row.label),
                    color,
                    row.active,
                    x,
                    y + text_dy,
                ));
            }
            side_items.push((
                if cfg!(target_os = "macos") {
                    "⌘T  nova farejada".into()
                } else {
                    "Ctrl+Shift+T  nova farejada".into()
                },
                theme.muted,
                false,
                16.0 * s,
                height as f32 - pad - rh + text_dy,
            ));
        }
        let ui_metrics = Metrics::new((13.0 * self.scale).round(), self.cell_height);
        self.side_rows.resize_with(side_items.len(), || {
            (String::new(), Buffer::new_empty(ui_metrics))
        });
        self.side_rows.truncate(side_items.len());
        for ((key, buffer), (text, color, bold, _, _)) in self.side_rows.iter_mut().zip(&side_items)
        {
            let new_key = format!("{text}|{color:?}|{bold}|{}", self.ui_family);
            if *key == new_key && buffer.metrics() == ui_metrics {
                continue;
            }
            buffer.set_metrics(ui_metrics);
            buffer.set_wrap(Wrap::None);
            buffer.set_size(None, Some(self.cell_height));
            let mut attrs = Attrs::new()
                .family(Family::Name(&self.ui_family))
                .color(GColor::rgb(color.r, color.g, color.b));
            if *bold {
                attrs = attrs.weight(Weight::SEMIBOLD);
            }
            buffer.set_text(text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut self.font_system, false);
            *key = new_key;
        }
        let side_clip = (side_w - 10.0 * self.scale) as i32;
        let side_areas = self
            .side_rows
            .iter()
            .zip(&side_items)
            .map(|((_, buffer), item)| TextArea {
                buffer,
                left: item.3,
                top: item.4,
                scale: 1.0,
                bounds: TextBounds {
                    left: 0,
                    top: 0,
                    right: side_clip,
                    bottom: height as i32,
                },
                default_color: GColor::rgb(item.1.r, item.1.g, item.1.b),
                custom_glyphs: &[],
            });

        self.viewport
            .update(&self.queue, Resolution { width, height });
        let text_areas = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, (_, buffer))| TextArea {
                buffer,
                left,
                top: pad + i as f32 * ch,
                scale: 1.0,
                bounds: TextBounds {
                    left: side_w as i32,
                    top: 0,
                    right: width as i32,
                    bottom: height as i32,
                },
                default_color: GColor::rgb(
                    theme.foreground.r,
                    theme.foreground.g,
                    theme.foreground.b,
                ),
                custom_glyphs: &[],
            })
            .chain(side_areas);
        self.text_renderer
            .prepare(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.atlas,
                &self.viewport,
                text_areas,
                &mut self.swash_cache,
            )
            .expect("preparar texto");

        let screen: Vec<u8> = [width as f32, height as f32, 0.0, 0.0]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        self.queue.write_buffer(&self.rects.uniform, 0, &screen);
        let under_buf = RectPipeline::instance_buffer(&self.device, &under);
        let over_buf = RectPipeline::instance_buffer(&self.device, &over);

        let bg = default_bg.to_linear();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terminal"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg[0] as f64,
                            g: bg[1] as f64,
                            b: bg[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.rects.pipeline);
            pass.set_bind_group(0, &self.rects.bind_group, &[]);
            if let Some(buf) = &under_buf {
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..6, 0..under.len() as u32);
            }
            self.text_renderer
                .render(&self.atlas, &self.viewport, &mut pass)
                .expect("desenhar texto");
            if let Some(buf) = &over_buf {
                pass.set_pipeline(&self.rects.pipeline);
                pass.set_bind_group(0, &self.rects.bind_group, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..6, 0..over.len() as u32);
            }
        }
        self.queue.submit(Some(encoder.finish()));
        self.atlas.trim();
    }
}

/// Converte a posição de uma célula na tela em ponto da grade (considerando a rolagem).
pub fn viewport_to_point(row: usize, col: usize, display_offset: usize) -> Point {
    Point::new(Line(row as i32 - display_offset as i32), Column(col))
}

fn pick_font(fs: &FontSystem, wanted: Option<&str>) -> String {
    let available = |name: &str| {
        fs.db()
            .faces()
            .any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
    };
    // No Linux, vale a fonte que o usuário escolheu no sistema.
    let system = platform::system_font("monospace");
    let candidates = wanted.into_iter().chain(system.as_deref()).chain([
        "Cascadia Mono",
        "Cascadia Code",
        "Consolas",
        "SF Mono",
        "Menlo",
        "JetBrains Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
    ]);
    for name in candidates {
        if available(name) {
            return name.to_string();
        }
    }
    "monospace".to_string()
}

fn pick_ui_font(fs: &FontSystem) -> String {
    let available = |name: &str| {
        fs.db()
            .faces()
            .any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
    };
    let system = platform::system_font("sans-serif");
    [
        "Segoe UI Variable Text",
        "Segoe UI",
        ".SF NS",
        "Helvetica Neue",
        "Inter",
        "Noto Sans",
        "DejaVu Sans",
    ]
    .into_iter()
    .chain(system.as_deref())
    .find(|n| available(n))
    .unwrap_or("sans-serif")
    .to_string()
}

fn resolve_fg(color: AnsiColor, flags: Flags, colors: &Colors, theme: &Theme) -> Rgb {
    // Negrito com cor ANSI básica usa a versão clara, como a maioria dos terminais.
    if let AnsiColor::Named(n) = color {
        let i = n as usize;
        if flags.contains(Flags::BOLD) && i < 8 {
            return resolve(AnsiColor::Indexed(i as u8 + 8), colors, theme);
        }
    }
    resolve(color, colors, theme)
}

fn resolve(color: AnsiColor, colors: &Colors, theme: &Theme) -> Rgb {
    let from = |c: alacritty_terminal::vte::ansi::Rgb| Rgb {
        r: c.r,
        g: c.g,
        b: c.b,
    };
    match color {
        AnsiColor::Spec(c) => from(c),
        AnsiColor::Indexed(i) => colors[i as usize]
            .map(from)
            .unwrap_or(theme.palette[i as usize]),
        AnsiColor::Named(n) => {
            if let Some(c) = colors[n] {
                return from(c);
            }
            let i = n as usize;
            if i < 16 {
                return theme.palette[i];
            }
            match n {
                NamedColor::Background => theme.background,
                NamedColor::Cursor => theme.cursor,
                NamedColor::DimForeground => theme.foreground.mix(theme.background, 0.4),
                NamedColor::BrightForeground => theme.foreground,
                NamedColor::Foreground => theme.foreground,
                _ => {
                    // DimBlack..DimWhite
                    let dim = (i as i64 - NamedColor::DimBlack as i64).clamp(0, 7) as usize;
                    theme.palette[dim].mix(theme.background, 0.4)
                }
            }
        }
    }
}
