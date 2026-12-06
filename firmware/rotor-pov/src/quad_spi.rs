//! Driver SPI Quad (DMA) para 3 fitas HD107S / APA102 em paralelo no ESP32-C3.
//!
//! Mapeamento de pinos (esquema 05 §3):
//! - `CLK`     → GPIO10 (SPI2 SCK)
//! - `DATA P1` → GPIO6  (SPI2 SIO0)
//! - `DATA P2` → GPIO5  (SPI2 SIO1)
//! - `DATA P3` → GPIO7  (SPI2 SIO2)
//! - `SIO3`    → GPIO4  (livre, usado como 4º bit dummy do periférico Quad)
//!
//! Em modo Quad MSB-first no ESP32-C3, cada byte transmitido pelo SPI sai em
//! 2 pulsos de clock (nibble alto primeiro, nibble baixo depois), com:
//!   bit 0/4 → SIO0 (P1), bit 1/5 → SIO1 (P2), bit 2/6 → SIO2 (P3), bit 3/7 → SIO3 (0).
//! Assim, 1 byte por fita (8 bits) vira 4 bytes no buffer Quad-SPI.

use esp_hal::{
    Blocking,
    spi::master::{Address, Command, DataMode, SpiDma},
};

use crate::config::{BLACK, INVERT_VERTICAL, NUM_LEDS, Rgb};

/// Bytes por fita em um quadro APA102/HD107S:
/// 4 bytes de início (0x00) + NUM_LEDS × 4 bytes + 4 bytes de fim (0xFF).
pub const STRIP_FRAME_BYTES: usize = 4 + NUM_LEDS * 4 + 4;

/// Tamanho do buffer Quad-SPI (4 bytes Quad para cada byte de fita).
pub const QUAD_FRAME_BYTES: usize = STRIP_FRAME_BYTES * 4;

/// Tabela de espalhamento: distribui os 8 bits de um byte nas posições de SIO0
/// (bits 28, 24, 20, 16, 12, 8, 4, 0) de uma palavra `u32` big-endian.
const fn build_spread_lut() -> [u32; 256] {
    let mut lut = [0u32; 256];
    let mut x = 0usize;
    while x < 256 {
        let mut w = 0u32;
        let mut bit = 0u32;
        while bit < 8 {
            if ((x as u32) >> bit) & 1 != 0 {
                w |= 1u32 << (bit * 4);
            }
            bit += 1;
        }
        lut[x] = w;
        x += 1;
    }
    lut
}

static SPREAD: [u32; 256] = build_spread_lut();

/// Entrelaça 3 bytes (um por painel) em 4 bytes Quad-SPI.
#[inline(always)]
pub fn pack_quad_byte(p1: u8, p2: u8, p3: u8) -> [u8; 4] {
    let w = SPREAD[p1 as usize] | (SPREAD[p2 as usize] << 1) | (SPREAD[p3 as usize] << 2);
    w.to_be_bytes()
}

/// Preenche o buffer Quad-SPI completo para um quadro dos 3 painéis.
/// `pixel(painel, y)` recebe `painel` em `0..3` e `y` em `0..NUM_LEDS`
/// (onde `y = 0` é a base do cilindro e `y = NUM_LEDS - 1` é o topo).
#[inline]
pub fn encode_frame<F>(buf: &mut [u8; QUAD_FRAME_BYTES], brightness: u8, mut pixel: F)
where
    F: FnMut(usize, usize) -> Rgb,
{
    let mut off = 0usize;

    // Start frame: 4 bytes 0x00 em cada fita → 16 bytes 0x00 no Quad.
    buf[0..16].fill(0x00);
    off += 16;

    let hdr_byte = 0xE0 | (brightness & 0x1F);
    let hdr_quad = pack_quad_byte(hdr_byte, hdr_byte, hdr_byte);

    for led in 0..NUM_LEDS {
        let y = if INVERT_VERTICAL { NUM_LEDS - 1 - led } else { led };
        let (r0, g0, b0) = pixel(0, y);
        let (r1, g1, b1) = pixel(1, y);
        let (r2, g2, b2) = pixel(2, y);

        buf[off..off + 4].copy_from_slice(&hdr_quad);
        off += 4;
        buf[off..off + 4].copy_from_slice(&pack_quad_byte(b0, b1, b2));
        off += 4;
        buf[off..off + 4].copy_from_slice(&pack_quad_byte(g0, g1, g2));
        off += 4;
        buf[off..off + 4].copy_from_slice(&pack_quad_byte(r0, r1, r2));
        off += 4;
    }

    // End frame: 4 bytes 0xFF em cada fita (32 pulsos de clock extras ≥ NUM_LEDS/2).
    let end_quad = pack_quad_byte(0xFF, 0xFF, 0xFF);
    for _ in 0..4 {
        buf[off..off + 4].copy_from_slice(&end_quad);
        off += 4;
    }
}

/// Driver de alto nível para enviar quadros às 3 fitas via SPI2 Quad + DMA.
pub struct QuadStrips<'d> {
    spi: SpiDma<'d, Blocking>,
    buf: [u8; QUAD_FRAME_BYTES],
}

impl<'d> QuadStrips<'d> {
    pub fn new(spi: SpiDma<'d, Blocking>) -> Self {
        Self {
            spi,
            buf: [0u8; QUAD_FRAME_BYTES],
        }
    }

    /// Codifica e transmite um quadro às 3 fitas em paralelo.
    #[inline]
    pub fn send<F>(&mut self, brightness: u8, pixel: F)
    where
        F: FnMut(usize, usize) -> Rgb,
    {
        encode_frame(&mut self.buf, brightness, pixel);
        let _ = self.spi.half_duplex_write(
            DataMode::Quad,
            Command::None,
            Address::None,
            0,
            &self.buf,
        );
    }

    /// Apaga todos os LEDs das 3 fitas.
    pub fn clear(&mut self) {
        self.send(0, |_, _| BLACK);
    }
}
