//! Cenas POV embutidas para o Hologram Orbiter v4.0 (29 LEDs × 180 colunas).
//!
//! Toda a matemática usa inteiros e tabela de seno (zero ponto flutuante no laço
//! crítico) para renderizar cada coluna em poucos microssegundos.

use crate::{
    config::{BLACK, CALIBRATION_DURATION_MS, NUM_COLS, NUM_LEDS, Rgb, SCENE_DURATION_MS},
    font::glyph_5x7,
};
use protocolo_pov::DisplayMode;

/// Cenas disponíveis no carrossel automático.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Calibracao,
    Texto,
    Globo,
    Helice,
    Vortice,
}

impl Scene {
    /// Seleciona a cena atual com base no tempo decorrido (ms) em modo POV.
    pub fn from_elapsed_ms(elapsed_ms: u64) -> Self {
        if elapsed_ms < CALIBRATION_DURATION_MS {
            return Scene::Calibracao;
        }
        let demo_ms = elapsed_ms - CALIBRATION_DURATION_MS;
        match (demo_ms / SCENE_DURATION_MS) % 4 {
            0 => Scene::Texto,
            1 => Scene::Globo,
            2 => Scene::Helice,
            _ => Scene::Vortice,
        }
    }
}

/// Tabela de seno de 180 pontos (`sin(2π·i/180) * 127`), valores em `-127..=127`.
/// Calculada em tempo de compilação com aproximação de Bhaskara (erro < 1 LSB).
const fn build_sin_180() -> [i8; NUM_COLS] {
    let mut lut = [0i8; NUM_COLS];
    let mut i = 0usize;
    while i < NUM_COLS {
        // Ângulo em graus: deg = i * 2 (0..358).
        let deg = (i * 2) as i32;
        let (neg, x) = if deg <= 180 {
            (false, deg)
        } else {
            (true, deg - 180)
        };
        // Bhaskara I: sin(x°) ≈ 4x(180 - x) / (40500 - x(180 - x))
        let prod = x * (180 - x);
        let val = (4 * prod * 127) / (40500 - prod);
        let signed = if neg { -val } else { val };
        lut[i] = signed as i8;
        i += 1;
    }
    lut
}

static SIN180: [i8; NUM_COLS] = build_sin_180();

#[inline(always)]
fn sin_col(col: usize) -> i32 {
    SIN180[col % NUM_COLS] as i32
}

/// Roda de matiz HSV simplificada (`h` em `0..=255`, saturação e valor plenos).
#[inline(always)]
pub fn hue_rgb(h: u8) -> Rgb {
    let region = h / 43;
    let rem = (h - region * 43) * 6;
    match region {
        0 => (255, rem, 0),
        1 => (255 - rem, 255, 0),
        2 => (0, 255, rem),
        3 => (0, 255 - rem, 255),
        4 => (rem, 0, 255),
        _ => (255, 0, 255 - rem),
    }
}

/// Formata `"XXXX RPM  XX FPS"` (16 bytes ASCII) sem usar alocação nem `core::fmt`.
#[inline]
pub fn format_rpm_fps(rpm: u32) -> [u8; 16] {
    let fps = (rpm * 3 + 30) / 60;
    let mut s = *b"   0 RPM   0 FPS";
    write_u32_right(&mut s[0..4], rpm.min(9999));
    write_u32_right(&mut s[9..12], fps.min(999));
    s
}

#[inline]
fn write_u32_right(dst: &mut [u8], mut val: u32) {
    let mut i = dst.len();
    loop {
        i -= 1;
        dst[i] = b'0' + (val % 10) as u8;
        val /= 10;
        if val == 0 || i == 0 {
            break;
        }
    }
}

/// Calcula a cor RGB para uma coluna angular `col` (`0..180`) e altura `y` (`0..29`,
/// sendo `0` a base e `28` o topo) no instante `t_ms`.
#[inline]
pub fn render_pixel(
    mode: DisplayMode,
    col: usize,
    y: usize,
    t_ms: u64,
    text: &[u8],
    text_rgb: Rgb,
    telem_text: &[u8; 16],
) -> Rgb {
    if mode == DisplayMode::Telemetria {
        // Mostra "XXXX RPM  XX FPS" parado (ou giro super lento) em verde/ciano nítido
        return scene_texto(col, y, t_ms / 3, telem_text, (0, 255, 160));
    }
    let scene = match mode {
        DisplayMode::Carousel => Scene::from_elapsed_ms(t_ms),
        DisplayMode::Calibracao => Scene::Calibracao,
        DisplayMode::Texto => Scene::Texto,
        DisplayMode::Globo => Scene::Globo,
        DisplayMode::Helice => Scene::Helice,
        DisplayMode::Vortice => Scene::Vortice,
        DisplayMode::CustomImage | DisplayMode::Telemetria => Scene::Texto,
    };
    match scene {
        Scene::Calibracao => scene_calibracao(col, y),
        Scene::Texto => scene_texto(col, y, t_ms, text, text_rgb),
        Scene::Globo => scene_globo(col, y, t_ms),
        Scene::Helice => scene_helice(col, y, t_ms),
        Scene::Vortice => scene_vortice(col, y, t_ms),
    }
}

/// Cena 0: Calibração e alinhamento dos 3 painéis.
/// - Anéis horizontais na base (0), equador (14) e topo (28)
/// - Meridianos em 0° (vermelho), 120° (verde) e 240° (azul) para checar
///   alinhamento do Hall e ordem `[P1, P2, P3]`.
#[inline]
fn scene_calibracao(col: usize, y: usize) -> Rgb {
    // 3 meridianos de 3 colunas de largura
    if col <= 1 || col == NUM_COLS - 1 {
        return (255, 30, 30); // 0° — Vermelho
    }
    if (59..=61).contains(&col) {
        return (30, 255, 30); // 120° — Verde
    }
    if (119..=121).contains(&col) {
        return (30, 80, 255); // 240° — Azul
    }
    // Marcação branca a cada 30° no equador
    if y == 14 && col % 15 == 0 {
        return (220, 220, 220);
    }
    // Anéis horizontais de referência
    if y == 0 || y == NUM_LEDS - 1 {
        return (140, 100, 20);
    }
    if y == 14 {
        return (40, 40, 50);
    }
    BLACK
}

/// Cena 1: Texto flutuante orbitando suavemente no cilindro.
/// Fonte 5×7 em escala 2× vertical (14 LEDs) e 2× horizontal (10 cols + 1 espaço = 11 cols).
#[inline]
fn scene_texto(col: usize, y: usize, t_ms: u64, text: &[u8], text_rgb: Rgb) -> Rgb {
    // Anéis sutis de moldura no topo e na base
    if y == 1 || y == NUM_LEDS - 2 {
        let h = ((col * 256 / NUM_COLS) as u8).wrapping_add((t_ms / 20) as u8);
        let (r, g, b) = hue_rgb(h);
        return (r / 4, g / 4, b / 4);
    }

    // Faixa vertical centralizada: LEDs 7..21 (14 LEDs = 7 linhas × 2)
    const Y_MIN: usize = 7;
    const Y_MAX: usize = Y_MIN + 14;
    if y < Y_MIN || y >= Y_MAX || text.is_empty() {
        return BLACK;
    }

    // Rotação lenta do texto (~1 volta a cada 6 s)
    let scroll = ((t_ms / 33) as usize) % NUM_COLS;
    let c = (col + scroll) % NUM_COLS;

    let max_chars = text.len().min(16);
    let char_idx = c / 11;
    let local_x = c % 11;
    if char_idx >= max_chars || local_x >= 10 {
        return BLACK;
    }

    let ch = text[char_idx].to_ascii_uppercase();
    let glyph = glyph_5x7(ch);
    let gx = local_x / 2; // 0..5
    // y = Y_MAX - 1 é o topo da letra (bit 0); y = Y_MIN é a base (bit 6)
    let gy = (Y_MAX - 1 - y) / 2; // 0..7

    if (glyph[gx] >> gy) & 1 != 0 {
        if text_rgb == (0, 0, 0) {
            let h = ((col * 256 / NUM_COLS) as u8).wrapping_add((t_ms / 15) as u8);
            hue_rgb(h)
        } else {
            text_rgb
        }
    } else {
        BLACK
    }
}

/// Cena 2: Globo 3D girando (paralelos, meridianos, equador e satélite inclinado).
#[inline]
fn scene_globo(col: usize, y: usize, t_ms: u64) -> Rgb {
    let rot = ((t_ms / 25) as usize) % NUM_COLS;
    let c = (col + rot) % NUM_COLS;

    // Satélite orbitando em órbita inclinada (senoide)
    let sat_phase = ((t_ms / 12) as usize) % NUM_COLS;
    let sat_y = (14 + (sin_col(col + sat_phase) * 11) / 127) as usize;
    let sat_dist = ((col + NUM_COLS - (NUM_COLS - sat_phase) % NUM_COLS) % NUM_COLS).min(
        ((NUM_COLS - sat_phase) % NUM_COLS + NUM_COLS - col) % NUM_COLS,
    );
    if y == sat_y && sat_dist <= 2 {
        return (255, 220, 60); // Satélite dourado brilhante
    }

    // Polos pulsantes
    if y == 0 || y == NUM_LEDS - 1 {
        let pulse = 120 + ((sin_col((t_ms / 15) as usize) + 127) / 2) as u8;
        return (pulse, pulse / 2, 20);
    }

    // Equador brilhante
    if y == 14 {
        return (0, 230, 255);
    }

    // Paralelos (±25° e ±55°)
    let is_parallel = y == 6 || y == 10 || y == 18 || y == 22;
    // 6 meridianos girando (a cada 30 colunas = 60°)
    let is_meridian = c % 30 <= 1;

    if is_parallel && is_meridian {
        return (180, 255, 255);
    }
    if is_meridian {
        return (30, 110, 255);
    }
    if is_parallel {
        return (0, 80, 180);
    }

    // Trilha tênue da órbita inclinada
    if y == sat_y {
        return (60, 40, 0);
    }

    BLACK
}

/// Cena 3: Dupla Hélice DNA girando em 3D com degraus de pares de bases.
#[inline]
fn scene_helice(col: usize, y: usize, t_ms: u64) -> Rgb {
    let phase = ((t_ms / 18) as usize) % NUM_COLS;
    // 2 voltas completas por 360° (frequência espacial 2×)
    let angle = (col * 2 + phase) % NUM_COLS;
    let y1 = (14 + (sin_col(angle) * 11) / 127) as usize;
    let y2 = (14 - (sin_col(angle) * 11) / 127) as usize;

    let d1 = y.abs_diff(y1);
    let d2 = y.abs_diff(y2);

    if d1 == 0 {
        return (0, 240, 255); // Fita A — Ciano
    }
    if d2 == 0 {
        return (255, 30, 140); // Fita B — Magenta
    }
    if d1 == 1 {
        return (0, 90, 130);
    }
    if d2 == 1 {
        return (120, 10, 60);
    }

    // Degraus (pares de bases) a cada 15 colunas (30°), entre as duas fitas
    let c_rot = (col + phase / 2) % NUM_COLS;
    if c_rot % 15 <= 1 {
        let lo = y1.min(y2);
        let hi = y1.max(y2);
        if y > lo && y < hi {
            return if (c_rot / 15) % 2 == 0 {
                (255, 200, 0) // Amarelo
            } else {
                (40, 230, 80) // Verde
            };
        }
    }

    BLACK
}

/// Cena 4: Vórtice arco-íris com onda senoidal dupla viajando pelo cilindro.
#[inline]
fn scene_vortice(col: usize, y: usize, t_ms: u64) -> Rgb {
    let phase1 = ((t_ms / 14) as usize) % NUM_COLS;
    let phase2 = (NUM_COLS - ((t_ms / 22) as usize) % NUM_COLS) % NUM_COLS;

    let w1 = (14 + (sin_col(col * 3 + phase1) * 11) / 127) as usize;
    let w2 = (14 + (sin_col(col * 2 + phase2) * 9) / 127) as usize;

    let d1 = y.abs_diff(w1);
    let d2 = y.abs_diff(w2);

    if d1 <= 1 {
        let h = ((col * 256 / NUM_COLS) as u8).wrapping_add((t_ms / 10) as u8);
        let (r, g, b) = hue_rgb(h);
        return if d1 == 0 { (r, g, b) } else { (r / 3, g / 3, b / 3) };
    }
    if d2 <= 1 {
        let h = ((col * 256 / NUM_COLS) as u8)
            .wrapping_add(128)
            .wrapping_sub((t_ms / 12) as u8);
        let (r, g, b) = hue_rgb(h);
        return if d2 == 0 { (r, g, b) } else { (r / 3, g / 3, b / 3) };
    }

    BLACK
}

/// Animação suave de espera quando o rotor está parado (< 300 RPM):
/// um único ponto azul/ciano subindo e descendo suavemente nas 3 fitas,
/// confirmando que o ESP32-C3 está vivo e pronto para girar.
#[inline]
pub fn render_standby(y: usize, t_ms: u64) -> Rgb {
    let period = 2000u64;
    let half = period / 2;
    let pos_ms = t_ms % period;
    let tri = if pos_ms < half {
        pos_ms
    } else {
        period - pos_ms
    };
    let head = ((tri * (NUM_LEDS as u64 - 1)) / half) as usize;
    let d = y.abs_diff(head);
    match d {
        0 => (0, 180, 255),
        1 => (0, 50, 90),
        _ => BLACK,
    }
}
