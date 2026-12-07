//! Arayüz simgeleri.
//!
//! Simgeler gömülü Phosphor Icons yazı tipinden (MIT) gelir. Kodda ham simge karakteri
//! kullanılmaz: her simge burada anlamlı bir adla tanımlanır ve metnin içinde sıradan bir
//! karakter gibi kullanılabilir (`format!("{} {}", icons::EXPORT, tr("Dışa Aktar"))`).
//! Phosphor'da karşılığı olmayan kurgu simgeleri ([`Custom`]) vektör olarak çizilir.

// Simge paletinin bir kısmı Faz 7'nin sonraki adımlarında kullanılacak.
#![allow(dead_code)]

#[allow(dead_code)]
pub mod phosphor;

use egui::{Color32, FontFamily, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use phosphor as ph;

/// Dolu (fill) ağırlıklı simge ailesi: seçili / etkin durumlar.
pub const FAMILY_FILL: &str = "icons-fill";
/// Kalın simge ailesi: küçük boyutlar ve vurgulu başlıklar.
pub const FAMILY_BOLD: &str = "icons-bold";

pub fn fill_family() -> FontFamily {
    FontFamily::Name(FAMILY_FILL.into())
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name(FAMILY_BOLD.into())
}

/// "simge  etiket" biçiminde metin.
pub fn label(icon: &str, text: &str) -> String {
    format!("{icon}  {text}")
}

// --- Oynatma ---------------------------------------------------------------
pub const GO_START: &str = ph::SKIP_BACK;
pub const GO_END: &str = ph::SKIP_FORWARD;
pub const PREV_FRAME: &str = ph::CARET_LEFT;
pub const NEXT_FRAME: &str = ph::CARET_RIGHT;
pub const PLAY: &str = ph::PLAY;
pub const PAUSE: &str = ph::PAUSE;
pub const LOOP: &str = ph::REPEAT;
pub const FULLSCREEN: &str = ph::CORNERS_OUT;
pub const FULLSCREEN_EXIT: &str = ph::CORNERS_IN;
pub const GRID: &str = ph::GRID_NINE;
pub const CLEAR_MARKS: &str = ph::ERASER;

// --- Timeline --------------------------------------------------------------
pub const TOOL_SELECT: &str = ph::CURSOR;
pub const TOOL_RAZOR: &str = ph::KNIFE;
pub const SPLIT: &str = ph::SCISSORS;
pub const RIPPLE_DELETE: &str = ph::BACKSPACE;
pub const FREEZE: &str = ph::SNOWFLAKE;
pub const UNDO: &str = ph::ARROW_U_UP_LEFT;
pub const REDO: &str = ph::ARROW_U_UP_RIGHT;
pub const SNAP: &str = ph::MAGNET;
pub const MAGNETIC_TRACK: &str = ph::ALIGN_LEFT;
pub const MARKER: &str = ph::BOOKMARK_SIMPLE;
pub const FIT_TIMELINE: &str = ph::ARROWS_OUT_LINE_HORIZONTAL;
pub const ZOOM: &str = ph::MAGNIFYING_GLASS;
pub const PLUS: &str = ph::PLUS;
pub const MINUS: &str = ph::MINUS;

// --- Track başlığı ---------------------------------------------------------
pub const VISIBLE: &str = ph::EYE;
pub const HIDDEN: &str = ph::EYE_SLASH;
pub const LOCK: &str = ph::LOCK_SIMPLE;
pub const UNLOCK: &str = ph::LOCK_SIMPLE_OPEN;
pub const MUTE: &str = ph::SPEAKER_SIMPLE_SLASH;
pub const SPEAKER: &str = ph::SPEAKER_SIMPLE_HIGH;
pub const SOLO: &str = ph::HEADPHONES;

// --- Klip rozetleri --------------------------------------------------------
pub const WARNING: &str = ph::WARNING;
pub const LINK: &str = ph::LINK_SIMPLE;
pub const SPEED: &str = ph::SPEEDOMETER;
pub const REVERSE: &str = ph::ARROWS_COUNTER_CLOCKWISE;
pub const EFFECT: &str = ph::SPARKLE;

// --- Klip ve medya türleri -------------------------------------------------
pub const VIDEO: &str = ph::FILM_STRIP;
pub const AUDIO: &str = ph::WAVEFORM;
pub const MUSIC: &str = ph::MUSIC_NOTES;
pub const PIANO: &str = ph::PIANO_KEYS;
pub const IMAGE: &str = ph::IMAGE;
pub const SOLID_COLOR: &str = ph::PAINT_BUCKET;
pub const SHAPE: &str = ph::SHAPES;
pub const TEXT: &str = ph::TEXT_T;
pub const NESTED: &str = ph::STACK;
pub const NESTED_AUDIO: &str = ph::STACK_SIMPLE;
pub const ADJUSTMENT: &str = ph::CIRCLE_HALF;
pub const SEQUENCE: &str = ph::FILM_SLATE;
pub const PROJECT: &str = ph::FILM_REEL;
pub const TRANSITION: &str = ph::INTERSECT;
pub const PLUGIN: &str = ph::PUZZLE_PIECE;
pub const AGENT: &str = ph::ROBOT;
pub const ASSISTANT: &str = ph::CHAT_CIRCLE_DOTS;
pub const SEND: &str = ph::PAPER_PLANE_RIGHT;
pub const PLUGS: &str = ph::PLUGS;
pub const PLUGS_CONNECTED: &str = ph::PLUGS_CONNECTED;
pub const X_CIRCLE: &str = ph::X_CIRCLE;
pub const CAPTIONS: &str = ph::SUBTITLES;

// --- Kütüphane -------------------------------------------------------------
pub const SEARCH: &str = ph::MAGNIFYING_GLASS;
pub const NEW_FOLDER: &str = ph::FOLDER_SIMPLE_PLUS;
pub const FOLDER: &str = ph::FOLDER_SIMPLE;
pub const FOLDER_OPEN: &str = ph::FOLDER_OPEN;
pub const FOLDER_UP: &str = ph::ARROW_BEND_LEFT_UP;
pub const GRID_VIEW: &str = ph::SQUARES_FOUR;
pub const LIST_VIEW: &str = ph::LIST;
pub const SORT_DESC: &str = ph::SORT_DESCENDING;
pub const SORT_ASC: &str = ph::SORT_ASCENDING;
/// Sıralama, filtre ve görünüm menüsü.
pub const FUNNEL: &str = ph::FUNNEL;
/// Şablonlar (başlangıç ekranı).
pub const TEMPLATE: &str = ph::CARDS;
/// Öğren / ilk adımlar.
pub const LEARN: &str = ph::GRADUATION_CAP;
/// Proje aç.
pub const OPEN: &str = ph::FOLDER_OPEN;
pub const STAR: &str = ph::STAR;
pub const REFRESH: &str = ph::ARROWS_CLOCKWISE;
pub const IMPORT: &str = ph::DOWNLOAD_SIMPLE;

// --- Şekiller --------------------------------------------------------------
pub const RECTANGLE: &str = ph::RECTANGLE;
pub const ELLIPSE: &str = ph::CIRCLE;
pub const ARROW: &str = ph::ARROW_RIGHT;
pub const LINE: &str = ph::LINE_SEGMENT;
pub const CALLOUT: &str = ph::CHAT_CIRCLE;
pub const BLUR_REGION: &str = ph::CHECKERBOARD;
pub const SPOTLIGHT: &str = ph::FLASHLIGHT;

// --- Özellikler paneli -----------------------------------------------------
pub const KEYFRAME: &str = ph::DIAMOND;
pub const FLIP_H: &str = ph::FLIP_HORIZONTAL;
pub const FLIP_V: &str = ph::FLIP_VERTICAL;
pub const DELETE: &str = ph::TRASH;
pub const CLOSE: &str = ph::X;
pub const DRAG_HANDLE: &str = ph::DOTS_SIX_VERTICAL;
pub const MOVE_UP: &str = ph::CARET_UP;
pub const MOVE_DOWN: &str = ph::CARET_DOWN;
pub const RESET: &str = ph::ARROW_COUNTER_CLOCKWISE;
pub const SAVE: &str = ph::FLOPPY_DISK;
pub const ALIGN_TEXT_LEFT: &str = ph::TEXT_ALIGN_LEFT;
pub const ALIGN_TEXT_CENTER: &str = ph::TEXT_ALIGN_CENTER;
pub const ALIGN_TEXT_RIGHT: &str = ph::TEXT_ALIGN_RIGHT;
pub const BOLD: &str = ph::TEXT_B;
pub const ITALIC: &str = ph::TEXT_ITALIC;
pub const UNDERLINE: &str = ph::TEXT_UNDERLINE;
pub const CROP: &str = ph::CROP;
pub const ANCHOR: &str = ph::CROSSHAIR_SIMPLE;
pub const LINKED: &str = ph::LINK_SIMPLE_HORIZONTAL;
pub const UNLINKED: &str = ph::LINK_SIMPLE_HORIZONTAL_BREAK;
pub const ALIGN_LEFT: &str = ph::ALIGN_LEFT;
pub const ALIGN_CENTER_H: &str = ph::ALIGN_CENTER_HORIZONTAL;
pub const ALIGN_RIGHT: &str = ph::ALIGN_RIGHT;
pub const ALIGN_TOP: &str = ph::ALIGN_TOP;
pub const ALIGN_CENTER_V: &str = ph::ALIGN_CENTER_VERTICAL;
pub const ALIGN_BOTTOM: &str = ph::ALIGN_BOTTOM;
pub const DISTRIBUTE_H: &str = ph::ARROWS_HORIZONTAL;
pub const DISTRIBUTE_V: &str = ph::ARROWS_VERTICAL;
pub const COPY: &str = ph::COPY;
pub const PASTE: &str = ph::CLIPBOARD_TEXT;

// --- Üst çubuk, kayıt, diyaloglar ------------------------------------------
pub const EXPORT: &str = ph::EXPORT;
pub const QUEUE: &str = ph::HOURGLASS_MEDIUM;
pub const RECORD: &str = ph::RECORD;
pub const STOP: &str = ph::STOP;
pub const MONITOR: &str = ph::MONITOR;
pub const WEBCAM: &str = ph::VIDEO_CAMERA;
pub const MIC: &str = ph::MICROPHONE;
pub const SYSTEM_AUDIO: &str = ph::SPEAKER_HIGH;
pub const CURSOR_CLICK: &str = ph::CURSOR_CLICK;
pub const DONE: &str = ph::CHECK_CIRCLE;
pub const CHECK: &str = ph::CHECK;
pub const KEY_UP: &str = ph::ARROW_UP;
pub const KEY_DOWN: &str = ph::ARROW_DOWN;
pub const KEY_LEFT: &str = ph::ARROW_LEFT;
pub const KEY_RIGHT: &str = ph::ARROW_RIGHT;
pub const KEY_BACKSPACE: &str = ph::BACKSPACE;
pub const ERROR: &str = ph::WARNING_CIRCLE;
pub const INFO: &str = ph::INFO;
pub const DOT: &str = ph::CIRCLE;
/// Tuval boyutu çapası: seçili / seçili değil.
pub const ANCHOR_ON: &str = ph::RECORD;
pub const ANCHOR_OFF: &str = ph::CIRCLE;
/// Alttaki katmana kırpılmış katman.
pub const CLIPPED: &str = ph::ARROW_ELBOW_DOWN_RIGHT;
pub const COMMAND: &str = ph::COMMAND;
pub const SETTINGS: &str = ph::GEAR_SIX;
pub const MENU: &str = ph::DOTS_THREE;
pub const KEYBOARD: &str = ph::KEYBOARD;
pub const SCRIPT: &str = ph::TERMINAL_WINDOW;
pub const SCOPES: &str = ph::CHART_BAR;
pub const MIXER: &str = ph::FADERS;
pub const PROPERTIES: &str = ph::SLIDERS_HORIZONTAL;
pub const TIMELINE: &str = ph::ROWS;
pub const SOURCE: &str = ph::MONITOR_PLAY;
pub const HOME: &str = ph::HOUSE;
pub const COLOR: &str = ph::PALETTE;
pub const SUN: &str = ph::SUN;
pub const MOON: &str = ph::MOON;
pub const SAVE_FILE: &str = ph::FLOPPY_DISK;
pub const OPEN_FILE: &str = ph::FOLDER_OPEN;
pub const NEW_FILE: &str = ph::FILE_PLUS;
pub const BELL: &str = ph::BELL;
pub const JOBS: &str = ph::LIST_CHECKS;
pub const COMPARE: &str = ph::SQUARE_SPLIT_HORIZONTAL;

// --- Görsel düzenleyici (Faz 10) ---------------------------------------------
pub const TOOL_MOVE: &str = ph::ARROWS_OUT_CARDINAL;
pub const TOOL_MARQUEE: &str = ph::SELECTION;
pub const TOOL_ELLIPSE_SELECT: &str = ph::CIRCLE_DASHED;
pub const TOOL_LASSO: &str = ph::LASSO;
pub const TOOL_WAND: &str = ph::MAGIC_WAND;
pub const TOOL_BRUSH: &str = ph::PAINT_BRUSH;
pub const TOOL_ERASER: &str = ph::ERASER;
pub const TOOL_BUCKET: &str = ph::PAINT_BUCKET;
pub const TOOL_GRADIENT: &str = ph::GRADIENT;
pub const TOOL_EYEDROPPER: &str = ph::EYEDROPPER;
pub const TOOL_HAND: &str = ph::HAND;
pub const TOOL_SPOT_HEAL: &str = ph::BANDAIDS;
pub const TOOL_HEAL: &str = ph::FIRST_AID;
pub const TOOL_CLONE: &str = ph::STAMP;
pub const TOOL_DODGE: &str = ph::SUN_DIM;
pub const TOOL_BURN: &str = ph::FLAME;
pub const TOOL_BLUR: &str = ph::DROP;
pub const TOOL_SHARPEN: &str = ph::TRIANGLE;
pub const CONTENT_FILL: &str = ph::SPARKLE;
pub const PERSPECTIVE: &str = ph::PERSPECTIVE;
pub const WARP: &str = ph::GRID_FOUR;
pub const LIQUIFY: &str = ph::WAVES;
pub const TOOL_QUICK_SELECT: &str = ph::PAINT_BRUSH_BROAD;
pub const QUICK_MASK: &str = ph::SELECTION_FOREGROUND;
pub const REFINE_EDGE: &str = ph::SELECTION_PLUS;
pub const ACTIONS: &str = ph::LIST_CHECKS;
pub const BATCH: &str = ph::FILES;
pub const LUT: &str = ph::SWATCHES;
pub const PIXEL_GRID: &str = ph::GRID_FOUR;
pub const LAYER_GROUP: &str = ph::FOLDER_SIMPLE;
pub const SELECT_ALL: &str = ph::SELECTION_ALL;
pub const SELECT_NONE: &str = ph::SELECTION_SLASH;
pub const SELECT_INVERT: &str = ph::SELECTION_INVERSE;
pub const SWAP_COLORS: &str = ph::SWAP;
pub const ROTATE_CW: &str = ph::ARROW_CLOCKWISE;
pub const ROTATE_CCW: &str = ph::ARROW_COUNTER_CLOCKWISE;
pub const IMAGE_DOC: &str = ph::IMAGE_SQUARE;
pub const MASK: &str = ph::SQUARE_HALF;
pub const FIT: &str = ph::ARROWS_OUT;
pub const LAYERS: &str = ph::STACK_SIMPLE;
pub const RULER: &str = ph::RULER;
pub const SHADOW: &str = ph::DROP_HALF_BOTTOM;
pub const ANIMATION: &str = ph::SPARKLE;
pub const BEAT: &str = ph::METRONOME;
pub const GROUP: &str = ph::SELECTION_ALL;
pub const UNGROUP: &str = ph::SELECTION_SLASH;
pub const RUBBER_BAND: &str = ph::CHART_LINE;
pub const SUBCLIP: &str = ph::FILM_SLATE;
pub const REPLACE: &str = ph::SWAP;
pub const CLIP_MARKER: &str = ph::FLAG_PENNANT;
pub const GLOW: &str = ph::SUN_DIM;
pub const BACKGROUND: &str = ph::SELECTION_BACKGROUND;
pub const COLLAPSE_TRACKS: &str = ph::ARROWS_IN_LINE_VERTICAL;
pub const EXPAND_TRACKS: &str = ph::ARROWS_OUT_LINE_VERTICAL;
pub const VELOCITY: &str = ph::WAVE_SINE;
pub const PEN: &str = ph::PEN_NIB;
pub const TRACK: &str = ph::CROSSHAIR;
pub const SPLIT_DIMENSIONS: &str = ph::ARROWS_SPLIT;
// Vektör persona'sı (Faz 12)
pub const TOOL_NODE: &str = ph::BEZIER_CURVE;
pub const TOOL_PENCIL: &str = ph::PENCIL_SIMPLE;
pub const TOOL_SLICE: &str = ph::KNIFE;
pub const POLYGON: &str = ph::HEXAGON;
pub const BOOL_UNION: &str = ph::UNITE;
pub const BOOL_SUBTRACT: &str = ph::SUBTRACT;
pub const BOOL_INTERSECT: &str = ph::INTERSECT;
pub const BOOL_EXCLUDE: &str = ph::EXCLUDE;
pub const VECTOR_LAYER: &str = ph::VECTOR_TWO;
pub const MAGNET: &str = ph::MAGNET;

/// Kurguya özgü, vektör olarak çizilen simgeler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Custom {
    MarkIn,
    MarkOut,
    Ripple,
    Roll,
    Slip,
    Slide,
    RateStretch,
    Insert,
    Overwrite,
    Lift,
    Extract,
    SyncLock,
}

/// Simge düğmelerinin kabul ettiği simge: yazı tipi glifi veya çizilen simge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Glyph(&'static str),
    Custom(Custom),
}

impl From<&'static str> for Icon {
    fn from(g: &'static str) -> Self {
        Icon::Glyph(g)
    }
}

impl From<Custom> for Icon {
    fn from(c: Custom) -> Self {
        Icon::Custom(c)
    }
}

/// Çizilen bir simgeyi `rect` içine (kare alan) çizer. Çizgi kalınlığı Phosphor Regular ile
/// uyumludur (boyutun ~1/14'ü).
pub fn paint_custom(painter: &Painter, rect: Rect, icon: Custom, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(s, s));
    let w = (s / 14.0).max(1.0);
    let stroke = Stroke::new(w, color);
    let p = |x: f32, y: f32| pos2(r.left() + x * s, r.top() + y * s);
    let line = |pts: &[(f32, f32)]| {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(Shape::line(pts, stroke));
    };
    let arrow = |from: (f32, f32), to: (f32, f32)| {
        let a = p(from.0, from.1);
        let b = p(to.0, to.1);
        painter.line_segment([a, b], stroke);
        let dir = (b - a).normalized();
        let n = vec2(-dir.y, dir.x);
        let head = s * 0.17;
        painter.add(Shape::line(
            vec![b - dir * head + n * head * 0.8, b, b - dir * head - n * head * 0.8],
            stroke,
        ));
    };
    let block = |x0: f32, y0: f32, x1: f32, y1: f32| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            (s * 0.06) as u8,
            stroke,
            egui::StrokeKind::Middle,
        );
    };
    match icon {
        Custom::MarkIn | Custom::MarkOut => {
            let brace = [
                (0.62, 0.12),
                (0.52, 0.14),
                (0.47, 0.22),
                (0.47, 0.40),
                (0.35, 0.50),
                (0.47, 0.60),
                (0.47, 0.78),
                (0.52, 0.86),
                (0.62, 0.88),
            ];
            let pts: Vec<(f32, f32)> = if icon == Custom::MarkIn {
                brace.to_vec()
            } else {
                brace.iter().map(|&(x, y)| (1.0 - x, y)).collect()
            };
            line(&pts);
        }
        Custom::Ripple => {
            line(&[(0.18, 0.18), (0.36, 0.18), (0.36, 0.82), (0.18, 0.82)]);
            arrow((0.48, 0.5), (0.90, 0.5));
        }
        Custom::Roll => {
            line(&[(0.30, 0.2), (0.43, 0.2), (0.43, 0.8), (0.30, 0.8)]);
            line(&[(0.70, 0.2), (0.57, 0.2), (0.57, 0.8), (0.70, 0.8)]);
            arrow((0.28, 0.5), (0.04, 0.5));
            arrow((0.72, 0.5), (0.96, 0.5));
        }
        Custom::Slip => {
            block(0.10, 0.26, 0.90, 0.74);
            arrow((0.5, 0.5), (0.24, 0.5));
            arrow((0.5, 0.5), (0.76, 0.5));
        }
        Custom::Slide => {
            line(&[(0.06, 0.24), (0.06, 0.76)]);
            line(&[(0.94, 0.24), (0.94, 0.76)]);
            block(0.38, 0.32, 0.62, 0.68);
            arrow((0.33, 0.5), (0.14, 0.5));
            arrow((0.67, 0.5), (0.86, 0.5));
        }
        Custom::RateStretch => {
            line(&[(0.10, 0.22), (0.10, 0.78)]);
            line(&[(0.90, 0.22), (0.90, 0.78)]);
            let zig: Vec<(f32, f32)> = (0..=7)
                .map(|i| {
                    let x = 0.18 + i as f32 * (0.64 / 7.0);
                    let y = if i == 0 || i == 7 {
                        0.5
                    } else if i % 2 == 1 {
                        0.34
                    } else {
                        0.66
                    };
                    (x, y)
                })
                .collect();
            line(&zig);
        }
        Custom::Insert => {
            block(0.06, 0.62, 0.38, 0.88);
            block(0.62, 0.62, 0.94, 0.88);
            arrow((0.5, 0.08), (0.5, 0.80));
        }
        Custom::Overwrite => {
            block(0.06, 0.62, 0.94, 0.88);
            arrow((0.5, 0.08), (0.5, 0.54));
        }
        Custom::Lift => {
            block(0.06, 0.62, 0.38, 0.88);
            block(0.62, 0.62, 0.94, 0.88);
            arrow((0.5, 0.80), (0.5, 0.10));
        }
        Custom::Extract => {
            block(0.06, 0.62, 0.48, 0.88);
            block(0.52, 0.62, 0.94, 0.88);
            arrow((0.5, 0.54), (0.5, 0.08));
        }
        Custom::SyncLock => {
            line(&[
                (0.34, 0.46),
                (0.34, 0.32),
                (0.38, 0.22),
                (0.5, 0.17),
                (0.62, 0.22),
                (0.66, 0.32),
                (0.66, 0.46),
            ]);
            block(0.24, 0.46, 0.76, 0.86);
            line(&[(0.36, 0.66), (0.64, 0.66)]);
            line(&[(0.42, 0.60), (0.36, 0.66), (0.42, 0.72)]);
            line(&[(0.58, 0.60), (0.64, 0.66), (0.58, 0.72)]);
        }
    }
}

/// Bir dizenin simge yazı tipi karakteri (Phosphor özel kullanım alanı) içerip içermediği.
pub fn is_icon_char(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}
