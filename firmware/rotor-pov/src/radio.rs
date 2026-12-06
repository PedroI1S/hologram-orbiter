//! Receptor ESP-NOW no ESP32-C3 do rotor (canal travado + double-buffer RGB565).

extern crate alloc;

use alloc::boxed::Box;
use esp_hal::peripherals::WIFI;
use esp_radio::{
    esp_now::{BROADCAST_ADDRESS, EspNow},
    wifi::{Config as WifiConfig, WifiController, sta::StationConfig},
};
use esp_println::println;
use protocolo_pov::{
    CHUNK_DATA_MAX, DisplayMode, IMG_BYTES, IMG_LEDS, IMG_TOTAL_CHUNKS, MAX_PACKET_LEN,
    MAX_TEXT_LEN, Packet, TelemetryPacket, WIFI_CHANNEL, crc32, decode, encode_telemetry,
    rgb565_to_rgb888,
};

use crate::config::{GLOBAL_BRIGHTNESS, Rgb};

const DEFAULT_TEXT: &[u8] = b"HOLOGRAM ORBITER";

/// Tabela Gamma 2.2 (sRGB -> linear para LEDs HD107S).
/// Corrige tons médios lavados e sombras cinzentas em fotos/imagens enviadas pelo site.
const GAMMA22: [u8; 256] = [
      0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,   0,
      1,   1,   1,   1,   1,   1,   1,   1,   1,   2,   2,   2,   2,   2,   2,   2,
      3,   3,   3,   3,   3,   4,   4,   4,   4,   5,   5,   5,   5,   6,   6,   6,
      7,   7,   7,   8,   8,   8,   9,   9,   9,  10,  10,  11,  11,  12,  12,  12,
     13,  13,  14,  14,  15,  15,  16,  16,  17,  17,  18,  19,  19,  20,  20,  21,
     22,  22,  23,  23,  24,  25,  25,  26,  27,  27,  28,  29,  30,  30,  31,  32,
     33,  33,  34,  35,  36,  37,  37,  38,  39,  40,  41,  42,  43,  43,  44,  45,
     46,  47,  48,  49,  50,  51,  52,  53,  54,  55,  56,  57,  58,  59,  60,  61,
     62,  63,  64,  65,  67,  68,  69,  70,  71,  72,  73,  75,  76,  77,  78,  79,
     81,  82,  83,  84,  86,  87,  88,  89,  91,  92,  93,  95,  96,  97,  99, 100,
    102, 103, 104, 106, 107, 109, 110, 112, 113, 115, 116, 118, 119, 121, 122, 124,
    125, 127, 128, 130, 132, 133, 135, 136, 138, 140, 141, 143, 145, 146, 148, 150,
    152, 153, 155, 157, 159, 160, 162, 164, 166, 168, 169, 171, 173, 175, 177, 179,
    181, 182, 184, 186, 188, 190, 192, 194, 196, 198, 200, 202, 204, 206, 208, 210,
    212, 214, 216, 218, 220, 223, 225, 227, 229, 231, 233, 235, 238, 240, 242, 244,
    246, 249, 251, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
];

pub struct RadioLink<'d> {
    _wifi: WifiController<'d>,
    esp_now: EspNow,
    pub mode: DisplayMode,
    pub brightness: u8,
    /// `(0, 0, 0)` = modo arco-íris automático no texto.
    pub text_rgb: Rgb,
    text: [u8; MAX_TEXT_LEN],
    text_len: usize,
    last_cmd_seq: Option<u16>,
    img_active: Box<[u8; IMG_BYTES]>,
    img_staging: Box<[u8; IMG_BYTES]>,
    staging_frame_id: u16,
    staging_mask: u64,
    pub has_image: bool,
    pub rx_packets: u32,
    tx_seq: u16,
}

impl<'d> RadioLink<'d> {
    pub fn new(wifi_periph: WIFI<'d>) -> Self {
        let mut wifi = WifiController::new(wifi_periph, Default::default())
            .expect("falha ao inicializar WifiController");
        wifi.set_config(&WifiConfig::Station(StationConfig::default()))
            .expect("falha ao configurar Wi-Fi STA para ESP-NOW");

        let esp_now = wifi.esp_now();
        let _ = esp_now.set_channel(WIFI_CHANNEL);

        let mut text = [b' '; MAX_TEXT_LEN];
        text[..DEFAULT_TEXT.len()].copy_from_slice(DEFAULT_TEXT);

        Self {
            _wifi: wifi,
            esp_now,
            mode: DisplayMode::Carousel,
            brightness: GLOBAL_BRIGHTNESS,
            text_rgb: (0, 0, 0),
            text,
            text_len: DEFAULT_TEXT.len(),
            last_cmd_seq: None,
            img_active: Box::new([0u8; IMG_BYTES]),
            img_staging: Box::new([0u8; IMG_BYTES]),
            staging_frame_id: 0,
            staging_mask: 0,
            has_image: false,
            rx_packets: 0,
            tx_seq: 1,
        }
    }

    /// Envia telemetria leve (17 bytes: RPM, FPS e bateria) para a base via ESP-NOW.
    pub fn send_telemetry(&mut self, rpm: u32, bat_mv: u32) {
        let rpm16 = rpm.min(u16::MAX as u32) as u16;
        // 3 painéis varrem cada ponto 3x por volta → FPS = RPM * 3 / 60 = RPM / 20
        let fps16 = ((rpm * 3 + 30) / 60).min(u16::MAX as u32) as u16;
        let t = TelemetryPacket {
            seq: self.tx_seq,
            rpm: rpm16,
            fps: fps16,
            bat_mv: bat_mv.min(u16::MAX as u32) as u16,
            mode: self.mode as u8,
        };
        self.tx_seq = self.tx_seq.wrapping_add(1);
        let mut pkt = [0u8; MAX_PACKET_LEN];
        let n = encode_telemetry(&t, &mut pkt);
        if let Ok(waiter) = self.esp_now.send(&BROADCAST_ADDRESS, &pkt[..n]) {
            let _ = waiter.wait();
        }
    }

    /// Texto atual em fatia ASCII.
    #[inline]
    pub fn text(&self) -> &[u8] {
        &self.text[..self.text_len]
    }

    /// Lê um pixel `(col, y)` da imagem customizada ativa (layout col-major RGB565 LE)
    /// aplicando correção Gamma 2.2 e balanço de branco para LEDs HD107S.
    #[inline(always)]
    pub fn image_pixel(&self, col: usize, y: usize) -> Rgb {
        let idx = (col * IMG_LEDS + y) * 2;
        if idx + 1 >= IMG_BYTES {
            return (0, 0, 0);
        }
        let px = u16::from_le_bytes([self.img_active[idx], self.img_active[idx + 1]]);
        let (r8, g8, b8) = rgb565_to_rgb888(px);
        let r = GAMMA22[r8 as usize];
        // Balanço de branco para SMD RGB (verde ~85%, azul ~75% para branco neutro)
        let g = ((GAMMA22[g8 as usize] as u16 * 217) / 255) as u8;
        let b = ((GAMMA22[b8 as usize] as u16 * 192) / 255) as u8;
        (r, g, b)
    }

    /// Processa até 8 pacotes ESP-NOW pendentes sem bloquear o laço POV.
    /// Retorna `true` se o estado visual mudou.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for _ in 0..8 {
            let Some(rx) = self.esp_now.receive() else {
                break;
            };
            let Some(pkt) = decode(rx.data()) else {
                continue;
            };
            self.rx_packets = self.rx_packets.wrapping_add(1);

            match pkt {
                Packet::Cmd(cmd) => {
                    if self.last_cmd_seq == Some(cmd.seq) {
                        continue;
                    }
                    self.last_cmd_seq = Some(cmd.seq);
                    self.mode = cmd.mode;
                    if cmd.brightness > 0 {
                        self.brightness = cmd.brightness.clamp(1, 31);
                    }
                    self.text_rgb = cmd.text_rgb;
                    if cmd.text_len > 0 {
                        let n = (cmd.text_len as usize).min(MAX_TEXT_LEN);
                        self.text[..n].copy_from_slice(&cmd.text[..n]);
                        self.text_len = n;
                    }
                    changed = true;
                }
                Packet::ImgChunk(c) => {
                    if c.frame_id != self.staging_frame_id {
                        self.staging_frame_id = c.frame_id;
                        self.staging_mask = 0;
                    }
                    let offset = (c.chunk_idx as usize) * CHUNK_DATA_MAX;
                    let end = (offset + c.data.len()).min(IMG_BYTES);
                    let copy_len = end.saturating_sub(offset);
                    if copy_len > 0 {
                        self.img_staging[offset..offset + copy_len]
                            .copy_from_slice(&c.data[..copy_len]);
                        self.staging_mask |= 1u64 << c.chunk_idx;
                    }
                }
                Packet::ImgCommit(cm) => {
                    let full_mask = (1u64 << IMG_TOTAL_CHUNKS) - 1;
                    if cm.frame_id == self.staging_frame_id && self.staging_mask == full_mask {
                        let calc = crc32(&self.img_staging[..]);
                        if calc == cm.img_crc32 {
                            self.img_active.copy_from_slice(&self.img_staging[..]);
                            self.has_image = true;
                            self.mode = DisplayMode::CustomImage;
                            // Evita reprocessar commit repetido
                            self.staging_mask = 0;
                            changed = true;
                            println!("ESP-NOW: imagem #{} recebida (CRC OK)", cm.frame_id);
                        }
                    }
                }
                Packet::Telemetry(_) => {}
            }
        }
        changed
    }
}
