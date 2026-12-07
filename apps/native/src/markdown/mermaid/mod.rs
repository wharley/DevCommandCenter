//! A ```` ```mermaid ```` block drawn in the reply: the source becomes SVG in
//! Rust (`mermaid-rs-renderer`, no webview) in the theme's colors, then
//! pixels (resvg), off the main thread. The pixels are kept for the last
//! blocks seen, so a virtualized list that brings a row back draws it at
//! once. A source too large, or one that does not parse, stays as code with
//! the line marked (`block`). "Abrir no palco" hands the same source to the
//! stage (`DiagramOpener`), which draws it again, larger.

mod block;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui::{App, Hsla, RenderImage};
use mermaid_rs_renderer::{LayoutConfig, Theme, compute_layout, parse_mermaid_strict, render_svg};

pub(super) use block::mermaid_block;
pub(crate) use block::view_switch;

use crate::theme::ActiveTheme;
use crate::theme::color::{css_hex, mix_srgb};

/// Past these the block stays code ("grande demais para desenhar").
const MAX_SOURCE_BYTES: usize = 32 * 1024;
const MAX_SOURCE_LINES: usize = 512;
const MAX_GRAPH_ITEMS: usize = 256;
/// The longest side of the pixels, whatever the scale.
const MAX_SIDE: f32 = 2048.0;
/// Pixels per point in the reply (sharp on a Retina screen).
const REPLY_SCALE: f32 = 2.0;
/// Blocks whose pixels are kept.
const CACHE_ITEMS: usize = 32;

/// What "Abrir no palco" does with the source.
pub type OpenDiagram = dyn Fn(String, &mut gpui::Window, &mut App);

/// "Abrir no palco": the shell puts the diagram on the stage.
pub struct DiagramOpener(pub std::rc::Rc<OpenDiagram>);

impl gpui::Global for DiagramOpener {}

/// The theme's colors, as the SVG takes them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Palette {
    dark: bool,
    text: String,
    fill: String,
    border: String,
    line: String,
    ground: String,
}

impl Palette {
    pub(crate) fn of(cx: &App) -> Self {
        let theme = cx.theme();
        let colors = &theme.colors;
        let solid = |color: Hsla| css_hex(mix_srgb(color, color.a, colors.background));
        Self {
            dark: theme.appearance == crate::theme::Appearance::Dark,
            text: solid(colors.foreground),
            fill: solid(colors.muted),
            border: css_hex(mix_srgb(colors.foreground, 0.2, colors.background)),
            line: solid(colors.muted_foreground),
            ground: solid(colors.background),
        }
    }

    fn theme(&self) -> Theme {
        let mut theme = if self.dark {
            Theme::dark()
        } else {
            Theme::modern()
        };
        theme.font_family = crate::theme::fonts::SANS.into();
        // The light and dark presets differ (14, 16); the reply's code size.
        theme.font_size = 14.0;
        theme.background = "transparent".into();
        theme.primary_color = self.fill.clone();
        theme.primary_text_color = self.text.clone();
        theme.primary_border_color = self.border.clone();
        theme.line_color = self.line.clone();
        theme.secondary_color = self.ground.clone();
        theme.tertiary_color = self.ground.clone();
        theme.edge_label_background = self.ground.clone();
        theme.cluster_background = self.ground.clone();
        theme.cluster_border = self.border.clone();
        theme.text_color = self.text.clone();
        theme.sequence_actor_fill = self.fill.clone();
        theme.sequence_actor_border = self.border.clone();
        theme.sequence_actor_line = self.border.clone();
        theme.sequence_note_fill = self.ground.clone();
        theme.sequence_note_border = self.border.clone();
        theme.pie_title_text_color = self.text.clone();
        theme.pie_legend_text_color = self.text.clone();
        theme.pie_stroke_color = self.ground.clone();
        theme.pie_outer_stroke_color = self.border.clone();
        theme
    }
}

/// Why a block stays code.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Failure {
    /// The source does not parse: the line, when it can be told, and the
    /// parser's words.
    Syntax { line: Option<usize>, detail: String },
    /// Over the limits above.
    TooLarge,
}

/// The diagram's pixels and its size in points.
#[derive(Clone)]
pub(crate) struct Drawn {
    pub image: Arc<RenderImage>,
    pub size: (f32, f32),
}

pub(crate) type Outcome = Result<Drawn, Failure>;

type Key = (u64, Palette);

enum Slot {
    Drawing,
    Done(Outcome),
}

#[derive(Default)]
struct Cache {
    entries: VecDeque<(Key, Slot)>,
}

impl gpui::Global for Cache {}

fn key(source: &str, palette: &Palette) -> Key {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    (hasher.finish(), palette.clone())
}

/// The block's diagram: drawn, failed, or `None` while it is being drawn
/// (the first call starts it; the windows redraw when it is done).
pub(crate) fn drawing(source: &str, cx: &mut App) -> Option<Outcome> {
    let palette = Palette::of(cx);
    let key = key(source, &palette);
    let cache = cx.default_global::<Cache>();
    if let Some((_, slot)) = cache.entries.iter().find(|(each, _)| *each == key) {
        return match slot {
            Slot::Drawing => None,
            Slot::Done(outcome) => Some(outcome.clone()),
        };
    }
    cache.entries.push_back((key.clone(), Slot::Drawing));
    while cache.entries.len() > CACHE_ITEMS {
        cache.entries.pop_front();
    }
    let source = source.to_string();
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move {
                pixels(&source, &palette, REPLY_SCALE, false).map(|(pixmap, size)| Drawn {
                    image: render_image(pixmap),
                    size,
                })
            })
            .await;
        cx.update(|cx| {
            let cache = cx.default_global::<Cache>();
            if let Some((_, slot)) = cache.entries.iter_mut().find(|(each, _)| *each == key) {
                *slot = Slot::Done(outcome);
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

/// The diagram as a PNG on the theme's ground, `scale` pixels per point
/// (the stage's copy, which zooms and copies it like an image).
pub(crate) fn png(source: &str, palette: &Palette, scale: f32) -> Result<Vec<u8>, Failure> {
    let (pixmap, _) = pixels(source, palette, scale, true)?;
    pixmap.encode_png().map_err(|error| Failure::Syntax {
        line: None,
        detail: error.to_string(),
    })
}

/// The source laid out, ready to draw, and its size in points.
fn tree(source: &str, palette: &Palette) -> Result<(resvg::usvg::Tree, (f32, f32)), Failure> {
    if source.len() > MAX_SOURCE_BYTES
        || source.lines().count() > MAX_SOURCE_LINES
        || over_budget(source)
    {
        return Err(Failure::TooLarge);
    }
    let parsed = parse_mermaid_strict(source).map_err(|error| Failure::Syntax {
        line: error_line(source, &error),
        detail: error.to_string(),
    })?;
    if parsed.graph.nodes.len() + parsed.graph.edges.len() > MAX_GRAPH_ITEMS {
        return Err(Failure::TooLarge);
    }
    let theme = palette.theme();
    let config = LayoutConfig::default();
    let layout = compute_layout(&parsed.graph, &theme, &config);
    if let mermaid_rs_renderer::layout::DiagramData::Error(error) = &layout.diagram {
        return Err(Failure::Syntax {
            line: None,
            detail: error.message.clone(),
        });
    }
    let svg = render_svg(&layout, &theme, &config);
    let tree = resvg::usvg::Tree::from_str(&svg, &options()).map_err(|error| Failure::Syntax {
        line: None,
        detail: error.to_string(),
    })?;
    let size = tree.size();
    let (width, height) = (size.width(), size.height());
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return Err(Failure::TooLarge);
    }
    Ok((tree, (width, height)))
}

/// `grounded`: on the theme's background (the stage), else transparent
/// (the reply's card already is).
fn pixels(
    source: &str,
    palette: &Palette,
    scale: f32,
    grounded: bool,
) -> Result<(resvg::tiny_skia::Pixmap, (f32, f32)), Failure> {
    let (tree, (width, height)) = tree(source, palette)?;
    let scale = scale.min(MAX_SIDE / width.max(height));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(
        (width * scale).ceil().max(1.0) as u32,
        (height * scale).ceil().max(1.0) as u32,
    )
    .ok_or(Failure::TooLarge)?;
    if grounded {
        let ground = u32::from_str_radix(palette.ground.trim_start_matches('#'), 16).unwrap_or(0);
        let [_, red, green, blue] = ground.to_be_bytes();
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(red, green, blue, 255));
    }
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok((pixmap, (width, height)))
}

/// Geist for the labels; no image a source could point at is ever read.
fn options() -> resvg::usvg::Options<'static> {
    let mut options = resvg::usvg::Options::default();
    let fonts = options.fontdb_mut();
    fonts.load_font_data(crate::theme::fonts::SANS_REGULAR.to_vec());
    fonts.set_sans_serif_family(crate::theme::fonts::SANS);
    options.image_href_resolver = resvg::usvg::ImageHrefResolver {
        resolve_data: Box::new(|_, _, _| None),
        resolve_string: Box::new(|_, _| None),
    };
    options
}

/// GPUI draws BGRA, premultiplied as tiny-skia leaves it.
fn render_image(pixmap: resvg::tiny_skia::Pixmap) -> Arc<RenderImage> {
    let (width, height) = (pixmap.width(), pixmap.height());
    let mut pixels = pixmap.take();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = image::RgbaImage::from_raw(width, height, pixels).expect("the pixmap's size");
    Arc::new(RenderImage::new(vec![image::Frame::new(frame)]))
}

/// The parser fans grouped endpoints (`A & B --> C & D`) and class lists out
/// into every pair: a short source can ask for a huge graph. Every `&`,
/// connector run and comma counts, even in labels, so the guess is high.
fn over_budget(source: &str) -> bool {
    let groups = source.bytes().filter(|&byte| byte == b'&').count();
    let mut connectors = 0usize;
    let mut inside = false;
    for byte in source.bytes() {
        let connector = matches!(byte, b'-' | b'=' | b'~');
        connectors += usize::from(connector && !inside);
        inside = connector;
    }
    let edges = connectors
        .saturating_add(groups.saturating_mul(2))
        .saturating_add(groups.saturating_mul(groups) / 4);
    let classes = source
        .split(['\n', ';'])
        .any(|line| line.split_whitespace().next() == Some("class"));
    let commas = source.bytes().filter(|&byte| byte == b',').count();
    let assignments = if classes {
        commas.saturating_add(commas.saturating_mul(commas) / 4)
    } else {
        0
    };
    edges > MAX_GRAPH_ITEMS || assignments > MAX_GRAPH_ITEMS
}

/// The 1-based line a parse error is about. The strict parser often says
/// "1:1" and quotes the bad statement at the end of its message; that
/// statement's own line wins then.
fn error_line(source: &str, error: &mermaid_rs_renderer::ParseError) -> Option<usize> {
    let message = error.to_string();
    let quoted = message
        .rsplit_once(": ")
        .map(|(_, tail)| tail.trim())
        .filter(|tail| !tail.is_empty());
    if let Some(quoted) = quoted
        && let Some(at) = source.lines().position(|line| line.trim() == quoted)
    {
        return Some(at + 1);
    }
    let reported = message
        .split_whitespace()
        .find_map(|word| {
            let (line, column) = word.trim_end_matches([';', ',']).split_once(':')?;
            column.parse::<usize>().ok()?;
            line.parse::<usize>().ok()
        })
        .or_else(|| {
            message
                .split("line ")
                .nth(1)
                .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|digits| digits.parse().ok())
        })?;
    (reported > 1 && reported <= source.lines().count()).then_some(reported)
}
